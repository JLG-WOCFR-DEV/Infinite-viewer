# Independent moodboard documents

Status: accepted for the V1 implementation requested on 10 October 2026; implementation and qualification remain open.

## Problem

The current default Canvas is a projection of one catalogue root. Its `board_nodes` table has a unique
`(board_id, location_id)` index, and deleting a location deletes its node. Browse queries assume one Canvas placement
per location. Reusing those assumptions for user-created moodboards would prevent repeated occurrences, remove
references when a source disappears, and mix document composition with catalogue layout.

## Decision

Extend the existing `boards` and `board_nodes` model with independent document ownership, without a second divergent
store. Migration 22 preserves the existing board and node UUIDs and every node column. The legacy one-placement rule
moves to `board_legacy_locations`, whose `(board_id, location_id)` key maps to a stable node UUID. Rebuild node source
links as nullable `SET NULL` references and update all legacy writes and browse joins in the same change. Existing
Canvas behavior must be proved before exposing the new document model through IPC or UI.

Each document has an opaque UUID, a user name, a monotonic revision, a camera bookmark and a recoverable deletion
state. Each node has its own UUID, document UUID, parent, kind, rectangle, instance transform, stacking order,
lock state and content payload. Repeating an image creates another node referencing the same media resource.

Node identity determines picking, selection, movement, resize, grouping and navigation order. Media identity
determines preview reuse and texture residency. The renderer must therefore distinguish an instance key from
a media key before repeated occurrences enter its scene. Allocating a separate full texture for each occurrence
does not satisfy this decision.

Image references keep nullable catalogue asset and location links with `ON DELETE SET NULL`, together with private
relink evidence stored only in Rust/SQLite. A missing source remains a visible node with its geometry and descriptive
metadata. Removing a root, a node or a document never removes an original file. Relinking revalidates the native
source capability and fingerprint; the WebView supplies opaque IDs, never a filesystem path.

Composition transforms belong to the node and are separate from the asset's photo edits. Board layout preserves
intentional overlap and free placement. It does not pass user composition through the current Canvas packing
routine, which is intended for automatic catalogue layout.

Document mutations use immediate transactions and optimistic revision checks. History records bounded commands
and inverse changes, not a complete board snapshot on every pointer frame. A drag or resize commits once at gesture
end. Undo/Redo has a durable cursor and invalidates a superseded redo branch. Replay after a crash must either expose
the complete mutation or leave the previous document state intact.

Spatial queries operate on node rectangles and return bounded pages or deltas for the native viewport. Global
extents and distant overview representations are computed independently of detailed texture residency. Canonical
coordinates remain `f64`; the SQLite spatial index is a conservative candidate filter followed by an exact
canonical geometry check.

## Durable operation contract (schema 23)

Production mutations use `apply_board_operation(board_id, expected_revision, operation_id, command, timestamp)`.
Creation returns revision zero; every subsequent accepted command advances the revision. A retry must reuse the exact
original envelope; its timestamp may differ. A retained receipt returns the original commit revision and the current
revision without replaying the mutation. Reusing an operation ID with different contents or a different document fails.

The last 512 receipts are retained per document. An older receipt can no longer be acknowledged from the ledger;
its original revision is stale, so it fails closed instead of executing again. History retains up to 128 entries and
32 MiB per document, with at most 2 MiB per encoded command or history snapshot. A command changes at most 256 nodes,
including expanded descendants of a removed group; it rejects a larger subtree atomically. A document retains at most
100,000 node records including reversible removals, and a hierarchy has at most 64 levels. Note text is Unicode,
limited to 8,192 UTF-8 bytes. These storage limits do not qualify the native bulk-selection workflow beyond the public
payload boundary; that workflow remains part of the runtime integration.

Only changed composition rows enter before/after history. Removed nodes remain private tombstones, keeping their
nullable source links and source evidence. Undo never recreates a deleted catalogue location or rewrites an original.
Instance crop is separate from photo crop. Parent links organize world-space rectangles; the native runtime must
submit the member transforms of a group gesture in one semantic command. Group/ungroup keeps visible geometry.
Camera bookmarks have idempotent receipts but are navigation state: they do not enter undo history, clear redo or get
reverted by a composition undo. Document rename and recoverable deletion do enter history.

The durable cursor survives reopening. A new composition edit after undo discards the superseded redo branch while
retained receipts still acknowledge its previously committed operations. Mutation, history, revision and receipt share
an immediate SQLite transaction. Local process-stop tests cover the two pre-commit boundaries and post-commit lost ack.
Node pages and history availability return their observed revision for the future native/IPC consumer.

## Instance and media identities in the renderer

`SceneAsset.asset_key` remains the placement key for picking, geometry, selection, accessibility and motion.
`SceneAsset.media_key` identifies a shared preview resource. Atlas allocations, detail slots, placeholders and pending
uploads use media identity; public color/animation/preview diagnostics resolve an instance to its resource once.
A numeric key appearing in both namespaces does not alias the two sources. Gallery snapshots retain media resources
while their placement poses remain visible, and removing one occurrence does not evict a resource used by another.

The native host derives media keys from the asset/location tuple in a separate hash namespace. The hash itself is
not a source capability: live uploads still require a verified worker lease, location match and content hash; cached
uploads still validate the catalogue source and cached preview. Resource ingestion targets the shared binding rather
than choosing an arbitrary placement. Instance-dependent Photo operations keep the existing ambiguity rejection until
an explicit occurrence target is wired into the document workflow. Source pixels and camera state remain native.

These changes implement texture sharing for the existing scene boundary. They do not add a board content context,
canonical f64 GPU rebasing, note rendering, an overview or the moodboard composition UI.

## Spatial storage contract (schema 24)

Named documents have a persistent RTree partitioned by a private integer document key. Canonical bounds remain
`f64` in a regular STRICT table; [RTree floats are conservative candidates](https://www.sqlite.org/rtree.html#roundoff_error), followed by canonical bounds and rotated
rectangle intersection. Axis-aligned rectangles use direct edges rather than centre/half-width arithmetic so that
small widths at large world coordinates retain their far edge. Triggers update both tables inside the composition
transaction, including tombstone removal and undo/redo. Soft document deletion preserves its index for recovery,
but spatial reads reject deleted documents. Source disappearance does not remove a composition rectangle.

A spatial page hydrates at most 256 nodes and checks at most 1024 candidates. Its private cursor binds document,
revision and query bounds; callers must follow continuation even after an empty page. Cursor order is internal
spatial identity, not drawing order. SQLite sorting may inspect the entire overlapping candidate region, so the
wide and dense cases are measured explicitly and calls must run outside synchronous rendering. Global extents use
four indexed extrema over all present nodes. Group rectangles remain world-space data; descendant visibility on
collapse is applied by the future runtime, not by removing members from the persistent index.

Native SpatialHash insertion is capped at 4096 cells per object and one million bucket entries in total. Excess
objects enter an exact linear fallback. This bounds allocation while retaining every rectangle; query work can
still become linear with many excess objects. An aggregated distant overview and bounded texture residency remain
required. Storage APIs do not implement fit commands, note rendering, native gestures or the document UI.

## Precise renderer coordinates

Scene rectangles, native Canvas staging and the scene IPC payload retain `f64` coordinates. Picking and culling
use those canonical rectangles. Before GPU conversion, the renderer subtracts a nearby `f64` origin from image
positions and camera center. The shader and vertex ABI continue to use `f32` relative values.

The origin changes after camera displacement exceeds 2048 CSS pixels on either axis at the current zoom. A rebase
rebuilds the bounded resident vertex buffer; ordinary pan updates only the camera uniform. Gallery screen/world
conversion also retains `f64`, including held presentation geometry. When every Canvas node has a canonical
rectangle, the renderer skips fallback packing, whose output would otherwise be ignored by every draw. Legacy
catalogue overlap restoration still belongs to the native layout stage. This reduces translation error; enormous
quads and `f32` sizes do not acquire arbitrary precision. Distant overview remains separate integration work.

## Native document window

A scene can identify one independent document by UUID and revision, with an empty asset list. Rust reads the
document bookmark and its spatial pages; camera notifications stay within the native host. A window keeps at
most 1024 node records, reads pages of at most 256, and explicitly reports truncation in dense regions. Camera,
window generation, content scope and document revision fence stale results before installation. The installation
checks the revision under a SQLite writer fence; frame presentation and worker submission happen afterward.
When the latest open is rejected, the still-active document resumes under that scope generation and refreshes
its window; older pending pages remain invalid. A superseded open cannot reset a newer request's scope.
Cached coverage is renewed when either world span is more than four times the visible span. A completed fit
also refreshes once at its final camera, including preview LOD. Thus a broad, possibly truncated window cannot
reserve the same records indefinitely while the user zooms into a small region.

Each page hydrates geometry, ancestor visibility and validated source bindings in one read snapshot. Collapsed
ancestors hide descendants even when those ancestors are outside the queried region. Missing sources keep node
geometry and identity, with no media binding. The initial renderer projects image occurrences only; notes and
groups remain metadata until their visual and interaction paths are implemented.

An occurrence supplies its own placement, rotation and crop, independently of the source photo's crop and
orientation. Media residency is bounded to 64 unique nearby source identities. The real worker resolves and
uploads validated previews without returning paths or pixels to the WebView. Preview refinement currently runs
when pages are installed, including the final fit refresh; smaller camera changes inside cached coverage still
need adaptive refinement. Camera bookmarks
are saved by a semantic transition out of the document and advance its revision; window-close saving remains open.

The native document mutation API delegates to durable catalogue operations and refreshes an active document
after a committed revision. Editing gestures, document chrome, notes/groups drawing, bulk selection, distant
aggregation and the complete composition/Photo-return workflow are still required before F4/F5 can close.

## Visible fit targets

The native `viewport_board_fit` command identifies a document revision and a target: all visible content,
explicit node identities, or all content except a bounded list of identities. Include/exclude lists are limited
to 1024 unique present nodes from that document. This compact target also fits large selections without enumerating
every selected node across IPC; it does not yet implement the document's gesture selection state or editing tools.

SQLite reads canonical rotated bounds from its spatial entries, independently of resident nodes and previews.
Four indexed extrema walks skip descendants of collapsed/nonpresent ancestors. A snapshot-local hierarchy cache
is shared with viewport page projection and preserves depth/cycle validation. No source metadata or note payload
is needed for fitting. A mostly hidden document can require walking many extrema candidates; this cost belongs
to off-thread IO and is measured separately from camera interpolation and complete frames.
Explicit include targets use schema 24's unique node identity index before sorting their extrema; their
candidate work depends on the bounded target, rather than walking the whole document's extrema index.

Installation fences both the document revision and native content scope. Newer fit requests and actual pointer,
pan or zoom gestures invalidate pending results; pointer hover and animation ticks do not. Empty targets keep the
camera. The viewport keeps a 24 CSS pixel margin on each side and respects its reduced-motion setting.

The spatial fit camera path interpolates an on-screen anchor while zoom changes logarithmically. Zoom-out keeps
the current center's anchor visible; zoom-in brings the destination center's anchor smoothly toward the center.
Retargeting starts from the displayed camera and input remains interruptible. The classic camera path remains
available for existing Photo/Gallery transitions. Uncapped animated fits now use the controller's configured zoom
limits, including the document range of -32 to 32. These commands and paths still need document chrome in F5.

## Distant overview

Rust aggregates every exact visible candidate in the native window into at most 64 × 32 cells. The read is
revision-fenced, preserves collapsed-ancestor visibility and canonical f64 geometry, and reads neither source
bindings nor node payloads. Each cell retains a member count, a non-image count, a mean center, the union of its
canonical bounds and its largest edge. Missing-source nodes keep their positions. This is an off-thread scan
of the visible candidates, not a per-frame index query or an unbounded texture window.

The renderer uses a separate bounded vertex buffer for neutral screen-size dots. Their radius ranges from 2 to
6 CSS pixels according to density, remains stable across zoom/DPI and is rebased from f64 world coordinates.
Readable image singletons suppress their dots; non-image nodes and truncated detail windows retain their
representation. Notes/groups still require actual text/frame rendering in F5. Theme changes recolor the dots
without changing their world geometry. They carry no image picking IDs and require no media decoding.

The first page of a window loads its overview; later detail pages retain that aggregate snapshot. Revision,
content scope and window-generation guards apply before installation. Leaving the document or deleting it clears
the aggregate layer. Ordinary pan updates a camera uniform; an origin rebase reuploads the bounded glyph buffer.

The semantic reveal command accepts a document revision and a viewport point. Native screen-space hit testing
unions the visible dots under four CSS pixels of hit padding, then fits their cached region under the revision/content
and fit-intent fences. A miss keeps the camera and current intent. The typed Effect service transports only this
action and its count/result. Document chrome, gesture selection, aggregate accessibility and physical motion
qualification remain separate required work.

## Implementation sequence

1. Add document/node types and persistence, camera, revision guards and recoverable document deletion.
2. Add migration 22 after the durable trash journal (schema 21), and prove upgrade from schemas 16, 17 and 18,
   fault rollback, duplicate occurrences and missing-source preservation.
3. Add bounded history and test add/remove, group/ungroup, note, move and resize across restart.
4. Split renderer instance identity from media residency, then add board scene and Photo return context.
5. Add spatial catalogue queries, extents, overview and fit commands with optimized reports.
6. Add the document browser and composition controls using the existing Quiet Gallery primitives.
7. Prove the end-to-end multi-folder composition and reopening workflow before marking F3/F5 complete.

## Required evidence

- An empty database and schema-16/schema-17/schema-18 databases open with identical legacy catalogue, classification and Canvas data.
- Two nodes referencing the same image move independently and share validated preview resources.
- Removing a catalogue location leaves both occurrences present and explicitly missing; Undo can restore a removed node.
- A stale revision, invalid group parent, cyclic hierarchy, invalid rectangle or oversized command rolls back atomically.
- Camera, notes, groups, transforms and history survive closing and reopening the document.
- No file bytes, private source paths or per-frame camera state pass through Tauri.
- Browser and native E2E cover the actual document commands, with local Windows evidence required before a Windows claim.

This decision changes no existing data by itself. It is the contract for the F3/F4/F5 implementation, not a declaration
that moodboards are already delivered.

### Chrome des documents — 14 octobre 2026

Le chrome ajoute une section Moodboards indépendante des collections. La création, l’ouverture, le renommage,
le retour à la bibliothèque et les commandes Annuler/Rétablir passent par un service Effect et des schémas
partagés. La sélection de la bibliothèque est conservée ; un ajout accepte au plus 256 références chargées.
Les sélections hors de cette fenêtre ne sont pas tronquées silencieusement : le bouton reste indisponible.

`AppendAssets` calcule les rectangles dans la transaction Rust, sous le contenu existant, avec une marge de
32 unités et des intervalles de 24. La composition conserve les proportions sources et fournit une seule
entrée d’historique. Une réponse perdue garde le même identifiant d’opération pour la tentative suivante ;
un conflit de révision explicitement refusé permet une nouvelle action après actualisation.

Le document actif utilise une barre d’outils dédiée. Échap revient à la bibliothèque, Home cadre le document,
Cmd/Ctrl+Z annule et Cmd/Ctrl+Maj+Z rétablit. Les champs de saisie gardent la propriété de leurs touches.
Les raccourcis et menus de modification des originaux sont désactivés pendant cette session. Le diaporama et
les demandes d’aperçus du navigateur de sources ne pilotent plus le viewport du document.

La sortie et le changement de document attendent la sauvegarde de caméra native. Une caméra inchangée ne
crée pas de nouvelle révision ; la sauvegarde confirmée met à jour le contexte du moteur avant la prochaine
scène. Le service de lecture renvoie nom, révision, historique et nombre de nœuds depuis un seul snapshot
SQLite, sans coordonnées ni chemins privés.

Ce lot ne ferme pas F5 : la sélection et les gestes d’édition natifs, les notes/groupes dessinés, l’inspection
Photo d’une occurrence, la restauration automatique au redémarrage et la sauvegarde à la fermeture de fenêtre
restent à intégrer. Les preuves de qualification et les limites sont conservées dans
`artifacts/v1-finalisation/board-ui-2026-10-14/`.

Les tests clavier des documents vérifient les événements DOM logiques et la protection des champs, comme le
protocole existant de propriété du clavier. Le diagnostic physique conservé montre que ChromeDriver émet
Meta+W quand il reçoit une demande Meta+Z sur la disposition du poste ; il ne qualifie pas les touches
physiques. Les vérifications de souris/clavier/trackpad et de VoiceOver restent ouvertes.

### Sélection native des occurrences — 14 octobre 2026

Le moteur conserve un prédicat de sélection indépendant de la résidence détaillée : occurrences explicites,
ou tout le document avec des exclusions. Le jeton reste dans Rust, jusqu’à la limite documentaire de 100k
nœuds ; le chrome reçoit uniquement le document, sa révision, le compteur et une occurrence active éventuelle.
Les IDs des tombstones restent dans le prédicat pour que l’annulation d’un retrait retrouve la sélection.

Le catalogue calcule les compteurs et les bornes depuis les IDs, les flags de hiérarchie et l’index spatial,
sans charger les textes de notes, les ressources ni les pixels. Le cas explicite utilise les clés des nœuds ;
Tout sélectionner parcourt le document entier, même si le viewport n’en garde que 1024 occurrences détaillées.
Les descendants repliés sont exclus. Les lectures sont protégées par la révision et refusent les IDs étrangers.

Les actions de sélection sont sérialisées nativement et leur installation vérifie la révision, la portée du
viewport et l’époque du jeton. Les contours et états d’accessibilité des occurrences résidentes sont actualisés
en une passe ; les textures partagées et le picking restent inchangés. Une sélection identique évite tout upload
de sommets. La sélection globale sans exclusion colore aussi les repères éloignés.

Le chrome expose le clic, le clic modifié, Cmd/Ctrl+A, Cmd/Ctrl+Maj+A et Cadrer la sélection (Maj+Home).
Il garde les champs et surfaces modales propriétaires de leurs touches. La sélection demeure dans le host
lors d’un retour à la bibliothèque ou d’un changement de document. Sa persistance au redémarrage, les gestes
de déplacement/redimensionnement et les opérations géométriques de masse restent à terminer dans F4/F5.

Une resynchronisation du même document à la même révision conserve la portée et la couverture courantes,
si aucune nouvelle demande de scène ne les a dépassées. Une invalidation de couverture ou le dernier
raffinement après cadrage annonce immédiatement le chargement ; les contextes périmés restent refusés.
Le timeout intermittent du premier ajout observé pendant la recette reste non qualifié tant que sa cause
n’est pas établie, indépendamment des passages ultérieurs réussis.

### Ordre des demandes natives — 14 octobre 2026

Une sortie vers la bibliothèque pouvait recevoir sa génération après la sauvegarde asynchrone du bookmark.
Une nouvelle ouverture demandée entre-temps se retrouvait alors dépassée par cette ancienne sortie, qui
vidait la scène du moodboard. Le chrome conservait pourtant le document actif.

La génération est désormais réservée à l’entrée de la commande, avant les I/O de bookmark ou de catalogue.
Deux demandes consécutives du même UUID canonique et de la même révision partagent leur intention ; une
sortie ou un autre document intermédiaire impose une nouvelle génération. La capture du bookmark et les
mutations du catalogue de layout refusent les intentions périmées. Les pages déjà acceptées restent en place
quand seul le contexte de scène change ; les pages encore en vol sont re-demandées sous la nouvelle portée.
Une fenêtre en erreur est invalidée et peut reprendre son chargement.

Une régression native bloque la sortie après sa sauvegarde, accepte la demande plus récente puis libère
l’ancienne. Avant correction, le snapshot natif perdait son document ; après correction, l’ancienne sortie
est refusée et le nouveau document demeure actif. Cette barrière est compilée et enregistrée uniquement
avec la feature E2E. Le timeout historique au premier ajout reste distinct tant qu’aucune trace ne permet
de l’attribuer avec certitude à ce défaut ; le passage courant réussi ne suffit pas à fermer sa stabilité.

### Translation globale et historique de positions — 14 octobre 2026

`TranslateSelection` évalue le prédicat natif sur les nœuds du document, indépendamment de la résidence
GPU. Le déplacement d’un groupe inclut ses descendants, y compris repliés, une seule fois. Un verrouillage
du nœud ou d’un ancêtre protège la position. Un ancêtre retiré masque également le sous-arbre. Le cache
de hiérarchie conserve sa profondeur afin que les résultats déjà calculés ne contournent pas la limite de 64.

Le schéma 25 ajoute `board_geometry_history` et un compteur à chaque entrée d’historique. Une translation
stocke les x/y avant et après par occurrence, sans recopier texte, ressources, source ni autres retouches.
Annuler/Rétablir restaure ces doubles enregistrés au lieu de soustraire le delta, évitant une dérive aux
coordonnées éloignées. Les triggers spatiaux actualisent l’index dans la même transaction. Les révisions et
identifiants d’opération conservent leur validation et leur replay exact. Une erreur ne garde aucun déplacement
partiel ni branche d’historique modifiée.

La rétention reste à 128 entrées dans 32 MiB comptabilisés ; chaque ligne de positions ajoute une estimation
conservatrice de 128 octets. La suppression d’une entrée élimine ses lignes par FK cascade. Les commandes et
snapshots existants gardent leur limite de 2 MiB. Seule l’enveloppe interne de translation accepte jusqu’à
8 MiB pour le prédicat borné à 100k IDs ; elle ne fournit aucun tableau de positions au chrome. Cette limite
ne change aucun budget moteur, cache ou frame.

Le cas de 50k nœuds vérifie une entrée d’historique, les valeurs exactes après réouverture, Undo/Redo et le
nettoyage après création d’une nouvelle branche. Les cas de hiérarchie, de verrouillage, de référence étrangère,
de dépassement de coordonnées et de limite de profondeur disposent de régressions. Cette fondation ne rend
pas encore le déplacement par souris disponible : le pont de gestes, son aperçu natif, la validation de portée
et de sélection, les reçus sémantiques et les cas d’annulation restent à raccorder dans F4/F5.

### Pont de déplacement direct — 14 octobre 2026

Le pointeur transmet une portée de document (UUID, révision, génération de scène), une identité de geste
et des coordonnées écran. Rust choisit l’occurrence, décide entre pan et déplacement, conserve le point
de prise et le seuil de quatre pixels CSS. Il prépare les membres déplaçables avec le même prédicat de
verrouillage et de hiérarchie que la transaction. Les positions d’origine et le delta restent privés au host.

L’aperçu met à jour les rectangles résidents en un batch et recalcule le picking. Les textures partagées
restent en place ; un batch inchangé ne charge aucun sommet et un ID manquant refuse tout le batch. Les
pages ne remplacent pas cet aperçu pendant un déplacement ; le pan conserve ses requêtes spatiales.
Un changement de sélection, de révision, de portée, un zoom/pan ou une annulation restaure les rectangles
avant reprise de la fenêtre. Les lectures de sélection n’avancent plus l’époque si le prédicat/actif ne change pas.

Au relâchement, le writer applique `TranslateSelection` sur le thread d’I/O. Les fences de portée et de
sélection peuvent refuser l’action jusqu’avant commit, avec rollback du reçu, de la révision et des positions.
Aucune fence ne transforme un commit réussi en erreur après commit. L’identité de geste sert d’opération ;
le dernier end et son reçu sont retenus dans le runtime natif pour retrouver une réponse perdue sans rejouer le delta.
Le chrome reçoit uniquement ce reçu et les compteurs/historique du document, jamais le tableau des rectangles
ou la caméra. Une réponse incertaine bloque les autres écritures ; Réessayer garde l’enveloppe et Actualiser
abandonne le transport puis relit l’état durable, sans annuler une opération qui aurait déjà été commise.

Le runner de transport coalesce les mouvements en attente et conserve l’ordre begin/update/end. Son démontage
annule les sessions encore en vol ; la capture perdue ou pointercancel envoie cancel. Il ne possède aucun
picking, calcul mondial ou animation. La barre expose sa révision comme contrat de test pour attendre une
réponse d’historique quand le nombre d’images ne change pas. Redimensionnement/marquee, dessin des groupes/
notes, qualification physique/Windows et persistance complète restent ouverts.

### Reçu durable et réponse de geste — 14 octobre 2026

Le runtime distingue désormais le reçu SQLite du statut destiné au chrome. Il conserve le reçu dès le
retour de la transaction, avant la lecture du statut et toute présentation faillible. Si le statut échoue,
la scène adopte la révision déjà commise pour que sa sauvegarde de caméra puisse aboutir ; l’aperçu du
placement commis n’est pas restauré à son origine. Le statut sérialisé est lui aussi conservé avant la
présentation. Une annulation du transport abandonne la réponse incertaine sans annuler une écriture durable.

Un end retenu peut retrouver son reçu après expiration de sa portée. Le catalogue vérifie l’identité et
le hash de l’enveloppe avant de consulter la fence externe : cette reprise est une lecture. Une opération
absente, une enveloppe différente ou une nouvelle mutation restent soumises à la révision et à la portée
courantes. La récupération n’installe pas une scène qui a été remplacée par une autre intention.

Les points d’injection avant lecture du statut et après présentation sont compilés uniquement avec le
feature E2E. La régression native exerce une panne après commit, le départ de scène, la récupération du
statut et une seconde répétition du end. La sauvegarde de caméra peut avancer la révision du document ;
le reçu conserve séparément la révision du déplacement initial. Les tests ne confondent pas ces deux
révisions et vérifient qu’aucune entrée supplémentaire de déplacement n’apparaît.

### Redimensionnement proportionnel natif — 14 octobre 2026

Les quatre poignées sont dessinées par le renderer, avec une taille de sept pixels CSS et les couleurs de
sélection du thème. Le picking et le point de prise restent natifs. Le coin opposé est fixe ; le facteur
proportionnel suit la projection du geste sur la diagonale initiale. La prise conserve son décalage et
le franchissement du coin opposé ne retourne pas les images. Une composition très étirée conserve une
séparation de 24 pixels CSS entre ses poignées, sans modifier ses bornes mondiales ni son point fixe.

`ScaleSelection` utilise le même prédicat compact et les mêmes règles de hiérarchie/verrouillage que la
translation. Un groupe et ses descendants sont transformés une seule fois ; les nœuds verrouillés ou
protégés par un ancêtre le restent. La rotation, le crop, les textes et les liens source ne sont pas modifiés.
L’aperçu et la transaction partagent le transformateur f64 `BoardScale`. Les images résidentes conservent
leurs textures ; le relâchement produit une seule opération durable et une entrée d’historique.

Le schéma 26 ajoute `board_size_history`, lié par cascade aux lignes géométriques du schéma 25. Il ne
réécrit pas les anciens déplacements. Les nouveaux redimensionnements conservent les dimensions exactes
avant/après ; Annuler/Rétablir restaure ces valeurs au lieu d’inverser le facteur. La rétention conserve
les limites de 128 entrées et 32 MiB logiques, avec 192 octets conservateurs par ligne redimensionnée.
La migration, la réouverture, l’ancien historique mixte et le pruning sont couverts par des régressions.

Le transport frontend conserve les coordonnées écran et les reçus sémantiques existants. Les centres de
poignées utilisés par la recette native ne sont exposés que par une commande compilée avec la feature E2E.
L’accès clavier au redimensionnement, la sélection par rectangle, les notes/groupes dessinés et la recette
physique/Windows restent à compléter ; ce lot ne qualifie pas le parcours moodboard complet.

### Commandes accessibles de taille — 14 octobre 2026

La barre expose Agrandir/Réduire la sélection de 10 %, avec des boutons Base UI et les raccourcis
`Alt + Maj + ↑/↓`. Le propriétaire clavier refuse les événements déjà consommés, la composition,
les champs éditables et les menus/dialogues. Les commandes sont désactivées sans sélection et pendant
une réponse incertaine. Les champs conservent leur comportement natif.

La requête transmet uniquement la portée, l’identité d’opération et la direction. Rust résout le
prédicat et les membres modifiables, calcule le centre des bornes canoniques, prépare l’aperçu et
utilise la transaction `ScaleSelection`. Les poignées suivent l’aperçu natif pendant l’écriture.
Aucune géométrie ni caméra ne passe par le chrome. Une répétition retrouve l’enveloppe retenue ;
une direction différente réutilisant son identité est refusée. Réessayer conserve la requête exacte.

Le reçu des transformations inclut désormais les métadonnées de sélection à la révision du document.
Cela permet au chrome de conserver les commandes disponibles après une transformation, sans attendre
le remplacement de la scène. Les frontières Effect vérifient identité et révision ; un ancien reçu
sans sélection reste accepté et demande la lecture native habituelle. Ce changement n’ajoute aucun
flux de caméra ou tableau d’occurrences au frontend.

### Départ et accusé de révision — 14 octobre 2026

Une fermeture retire maintenant la portée du chrome avant l'I/O, en conservant le blocage des écritures.
La commande native de départ réserve l'intention de bibliothèque, enregistre la caméra et retire le document
sous le verrou d'admission des scènes. Une erreur restaure le document relu ; une nouvelle composition ne
peut démarrer avant l'accusé de départ. Cela évite qu'une scène sortante enregistre encore la caméra du
document tout juste composé et fasse avancer sa révision derrière le chrome.

Une mutation canonique peut également avancer la révision du host avant sa réponse au chrome. La demande
de scène qui accuse cette révision conserve alors la génération déjà active : elle n'invalide pas un cadrage
lancé après le commit. Cette coalescence exige la même identité, la révision exacte résidente et la génération
courante, sans départ intermédiaire. Les autres intentions conservent leur fence. Les régressions vérifient
ces refus, le départ terminé, le premier ajout retenu et l'acceptation effective du cadrage après resize.
