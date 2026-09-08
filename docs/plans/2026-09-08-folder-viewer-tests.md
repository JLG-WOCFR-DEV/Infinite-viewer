# Infinite Viewer — matrice de validation du recentrage dossiers

Compagnon du [plan d’exécution](2026-09-08-folder-viewer-plan.md). Date : 8 septembre 2026.
Tous les scénarios de la matrice sont **à implémenter/rejouer** tant qu’un rapport daté ne prouve pas leur réussite.
Les tests existants servent de socle et ne couvrent pas automatiquement les nouveaux comportements.

## 1. Niveaux de preuve

| Niveau                | Ce qu’il prouve                                                             | Ce qu’il ne prouve pas                                       |
| --------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------ |
| Rust pur              | Ordre, états, priorités, géométrie, annulations déterministes               | Intégration OS, pixels effectivement affichés                |
| Rust I/O et SQLite    | Portée filesystem, migrations, transactions, resolver/leases                | Gestes du périphérique et latence écran                      |
| TypeScript/Effect     | Schémas, adaptation UI, erreurs et ownership frontend                       | Moteur média/GPU natif                                       |
| Navigateur E2E        | Contrôles, focus, thèmes, scénario simulé, testids                          | Décodage natif, Finder, WebView natif, performance GPU       |
| Tauri E2E local       | Worker/IPC/WebView/renderer, fenêtres et reprise sur l’OS courant           | Autre OS, autre GPU ou mesure physique des photons           |
| Benchmark release     | Latences de la méthode instrumentée, mémoire, CPU/GPU selon instrumentation | Une valeur DOM ne devient pas un délai physique écran        |
| Vérification physique | Clavier, souris, trackpad, écrans, perception et assistive tech             | Distribution signée ou toutes les configurations matérielles |

Pas de test avec `sleep` pour simuler une course si une horloge/future contrôlée suffit. Pas de retry qui transforme
un échec intermittent en succès. Une collecte supplémentaire doit conserver le run initial et la nondétermination.

## 2. Corpus reproductibles

Générer les pixels dans un répertoire temporaire ou `generated-corpora/`, jamais dans un rapport ou un fichier de
configuration. Conserver sous `artifacts/` uniquement les résultats expurgés et les captures de validation autorisées.
N’utiliser aucune photo personnelle par défaut. Les scénarios réels sont manuels et gardent leurs médias privés.

| Corpus proposé     | Contenu                                                                           | Usage                                                     |
| ------------------ | --------------------------------------------------------------------------------- | --------------------------------------------------------- |
| `folder-scope`     | Racine, deux sous-dossiers, dossier frère, images à chaque niveau, fichier texte  | Portée directe/récursive et absence de lecture extérieure |
| `natural-order`    | `1`, `2`, `02`, `10`, nombres > u64, accents, noms égaux après repli, casse       | Tri déterministe et identités exactes                     |
| `source-identity`  | Copies distinctes, hardlink si disponible, lien symbolique, remplacement même nom | Resolver et réconciliation                                |
| `photo-small`      | 12 images reconnaissables avec identifiant graphique unique                       | Bonne image présentée, ordre et inversions                |
| `photo-1k`         | 1 000 images, tailles et ratios variés                                            | Parcours chaud, répétition, mémoire                       |
| `folder-10k`       | 10 000 fichiers mixtes répartis à différents niveaux                              | Priorité image ouverte, énumération et pagination         |
| `decode-range`     | Corpus existant 1–40 MP, enrichi si nécessaire                                    | Décodage progressif et limites                            |
| `retina-detail`    | Motifs source fins, profils ICC, alpha, orientations EXIF, source > 4096 px       | Qualité écran, vrai 100 %, tuilage                        |
| `board-legacy-v15` | Bases v15 avec rectangles, notes, classifications, plusieurs roots                | Migration sans perte                                      |
| `board-free`       | Deux boards, médias multi-roots, instances répétées, groupes, notes               | Documents, sélection, historique et reliaison             |
| `spatial-scale`    | 10k/50k/100k nœuds synthétiques, dont groupes et coordonnées lointaines           | Fenêtres, overview, précision et résidence                |

Chaque fixture a seed, version, nombre d’éléments et hashes de manifeste. Adapter les cas de nommage aux capacités
de l’OS : un cas non représentable doit être marqué non applicable, pas simulé avec un autre nom puis déclaré réussi.

## 3. Ouverture et portée filesystem

| ID   | Scénario et action                                                    | Résultat exigé                                                                           | Couche minimale       | Lot   |
| ---- | --------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | --------------------- | ----- |
| FS01 | Ouvrir une image dans `folder-scope`                                  | Seuls ses frères images sont navigables ; enfant/frère extérieur absents                 | Rust I/O              | F1    |
| FS02 | Ouvrir la dernière image du dossier                                   | L’actif exact apparaît ; précédente disponible, suivante indisponible                    | Rust pur + Tauri      | F1/F3 |
| FS03 | Dossier avec une seule image                                          | Deux directions indisponibles ; zoom et plein écran possibles                            | Rust + navigateur     | F1/F7 |
| FS04 | Dossier vide ou sans image                                            | État vide compréhensible ; aucun worker bloqué ni compteur faux                          | Rust + navigateur     | F1/F7 |
| FS05 | Noms naturels et nombres très longs                                   | Ordre total stable, aucune panique ni overflow                                           | Rust pur              | F1    |
| FS06 | Noms natifs non UTF-8/UTF-16 atypiques quand représentables           | Identité exacte conservée ; affichage peut être dégradé sans collision                   | Rust I/O par OS       | F1    |
| FS07 | Nom avec espaces, guillemets, caractères de shell                     | Ouverture correcte, aucun passage par une commande shell construite du nom               | Rust I/O + Tauri      | F3    |
| FS08 | Lien de dossier vers une autre racine                                 | Aucune exploration implicite hors portée                                                 | Rust I/O              | F1/F2 |
| FS09 | Accès refusé au parent, fichier ouvert autorisé                       | Photo visible si possible ; accès limité au parent proposé ; pas de faux dossier vide    | Tauri local           | F3    |
| FS10 | Image disparaît entre liste et décodage                               | Échec de cette source ; navigation/reprise possible ; pas de crash                       | Rust I/O              | F1/F2 |
| FS11 | Fichier remplacé au même chemin avant publication                     | Résultat périmé rejeté ; nouvelle source revalidée                                       | Rust I/O + worker     | F2/F4 |
| FS12 | Ouvrir image hors catalogue, base principale verrouillée/indisponible | Preview temporaire utilisable sans attendre le catalogue                                 | Rust I/O + Tauri      | F2    |
| FS13 | Ouvrir image pendant un scan lent                                     | Image prioritaire ; aucun verrou long ne bloque le rendu                                 | Tauri + release       | F2/F5 |
| FS14 | Fermer session pendant énumération                                    | Annulation, aucune mise à jour tardive de la session suivante                            | Rust contrôlé         | F1    |
| FS15 | Dossier 10k : noms connus avant EXIF complet                          | Ordre disponible sans décoder 10k fichiers ; total inconnu affiché honnêtement jusque-là | Rust I/O + release    | F1/F7 |
| FS16 | Changement watcher pendant maintien d’une flèche                      | Actif par identité conservé ; pas de réordre au milieu de la séquence                    | Rust contrôlé + Tauri | F1/G1 |
| FS17 | Ouverture explicite format reconnu par contenu, extension incorrecte  | Détection bornée, erreur claire si non supporté ; autres voisins non bloqués             | Worker + Tauri        | F2    |
| FS18 | Deux fichiers hardlink ou copies de contenu identique                 | Identité de localisation/occurrence correcte ; pas de fusion de noms accidentelle        | Rust I/O              | F2/G1 |

## 4. Scans, catalogue, sources et migrations

| ID   | Scénario et action                                      | Résultat exigé                                                                      | Couche minimale          | Lot   |
| ---- | ------------------------------------------------------- | ----------------------------------------------------------------------------------- | ------------------------ | ----- |
| DB01 | Scan récursif historique puis scan direct même racine   | Descendants, notes, classifications, collections et positions préservés             | SQLite intégration       | F2    |
| DB02 | Scan direct achevé avec un frère réellement supprimé    | Seul le fichier absent dans la portée est réconcilié                                | SQLite intégration       | F2    |
| DB03 | Permission perdue dans la portée                        | Réconciliation conservatrice ; pas de disparition globale                           | SQLite + Rust I/O        | F2    |
| DB04 | Modifier la récursion pendant le scan                   | Complétion de l’ancienne révision refusée/annulée                                   | SQLite + concurrence     | F2    |
| DB05 | Crash/annulation après quelques batches                 | Reprise ou abandon cohérent ; pas de scan partiel présenté comme complet            | SQLite + fault injection | F2    |
| DB06 | Migration base vide et v15 riche                        | Même identité des objets historiques, FK et `quick_check` valides                   | SQLite intégration       | F2/B1 |
| DB07 | Échec à chaque étape d’une migration risquée            | Transaction annulée ou migration entièrement publiée, jamais moitié de schéma       | SQLite fault injection   | F2/B1 |
| DB08 | Deux processus ouvrent la même base pendant migration   | Une migration, attente bornée/erreur explicite, aucun schéma intermédiaire visible  | Rust multiprocess        | F2/B1 |
| DB09 | Ancien binaire face à nouveau schéma                    | Refus explicite ou compatibilité démontrée ; aucune écriture destructrice           | Migration/compatibilité  | F2/B1 |
| DB10 | Promotion temporaire vers catalogue/board               | Correspondance atomique, aucun saut d’actif ni duplication de ressource incorrecte  | Rust + SQLite            | F2    |
| DB11 | Plusieurs sources, dont parent/enfant qui se recouvrent | Une localisation affichée une fois dans l’agrégation ; copies distinctes conservées | SQLite + runtime         | G1    |
| DB12 | Portées différentes pour deux favoris                   | Chaque compteur, requête, watcher et recherche respecte sa propre portée            | SQLite + navigateur      | G1    |
| DB13 | Retirer un favori pendant lecture                       | Watcher de cette source fermé, autres conservés ; aucun original ni node supprimé   | Rust + SQLite            | G1/B1 |
| DB14 | Déconnecter/reconnecter disque externe                  | État indisponible, référence conservée, restauration après revalidation             | Tauri physique           | G1    |
| DB15 | Débordement de file watcher                             | Rafraîchissement borné à sa portée, aucune exploration globale                      | Rust contrôlé + Tauri    | G1    |
| DB16 | Renommage existant avec Undo après ajout de portée      | Identités et caches valides, journal rename toujours cohérent                       | SQLite + Tauri existant  | F2/G1 |

## 5. Navigation, scheduler et livraison des previews

| ID   | Scénario et action                                   | Résultat exigé                                                                 | Couche minimale                | Lot   |
| ---- | ---------------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------ | ----- |
| NV01 | A demandée, B demandée, B finit avant A              | B reste présentée ; A peut enrichir son cache valide sans reprendre l’actif    | Runtime déterministe           | F4    |
| NV02 | 100 appuis droite avec décodages ralentis            | Cible calculée depuis l’intention, pas l’actif retardé ; file bornée           | Rust pur                       | F1/F4 |
| NV03 | Droite tenue puis inversion                          | Voisin arrière promu ; aucune réponse de l’ancien sens ne reprend le focus     | Runtime + release              | F5    |
| NV04 | Cible hors fenêtre metadata frontend                 | Navigation correcte côté Rust sans attendre une reconstruction JS              | Rust + Tauri                   | F1/F4 |
| NV05 | Première/dernière, Home/End                          | Limites prévisibles, aucune boucle implicite                                   | Rust + navigateur              | F1/F7 |
| NV06 | Changer de session pendant livraison de résultats    | Identité de session valide seulement ; jobs anciens libérés                    | Runtime + worker               | F4    |
| NV07 | Worker redémarre avec anciens événements en attente  | Ancienne génération refusée, jobs utiles replanifiés sans fuite                | Worker/runtime                 | F4    |
| NV08 | Renderer recréé après perte device                   | Textures invalidées ; source/session conservées ; nouvelle frame correcte      | Tauri natif                    | F4/F5 |
| NV09 | Lease dupliquée, expirée ou altérée                  | Rejet typé ; libération au plus une fois ; aucune lecture hors répertoire géré | Rust I/O                       | F4    |
| NV10 | Diagnostics legacy et runtime actifs                 | Un consommateur de jobs ; diagnostics ne volent pas les événements             | Runtime concurrence            | F4    |
| NV11 | Channel UI déconnecté puis réabonné                  | Snapshot cohérent ou resync ; rendu natif continue ; buffers bornés            | Runtime + Tauri                | F4    |
| NV12 | Freeze des notifications JS avec cible GPU prête     | La présentation native ne dépend pas du polling React                          | Tauri instrumenté              | F4    |
| NV13 | Deux demandes de même ressource/LOD                  | Un décodage, priorité augmentée sans job en double                             | Scheduler pur                  | F5    |
| NV14 | Cache disque invalide, cache RAM valide puis inverse | Source/fingerprint vérifiés ; bon fallback ; pas de cache corrompu affiché     | Cache/runtime                  | F5    |
| NV15 | Saturation des jobs de fond                          | La cible obtient le prochain travail admissible ; pas de queue infinie         | Scheduler pur + release        | F5    |
| NV16 | Pression mémoire en cours de parcours                | Fenêtre réduite, plafonds respectés, images actives protégées                  | Runtime + release              | F5    |
| NV17 | Fermer fenêtre/app au milieu d’upload                | Processus et leases terminent ; aucune écriture tardive dans session détruite  | Tauri natif                    | F4/F5 |
| NV18 | Fichier corrompu parmi des voisins sains             | L’erreur n’empêche pas la suite ; pas de boucle automatique de retry           | Worker + Tauri                 | F5/F7 |
| NV19 | Affinage de résolution                               | Même identité/orientation/crop/couleur ; nom et compteur synchrones            | Renderer + capture synthétique | F5    |
| NV20 | File active vide avec images toujours ouvertes       | Pas de repaint continu ; consommation idle conforme au budget existant         | Release arbre de processus     | F4/F5 |

## 6. Pixels, entrées et intégration native

| ID   | Scénario et action                                         | Résultat exigé                                                                 | Couche minimale                 | Lot      |
| ---- | ---------------------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------- | -------- |
| PX01 | Photo Retina 2× à Ajuster                                  | Résolution choisie selon pixels physiques ; pas de plafond artificiel 640/1280 | Renderer + physique             | F5       |
| PX02 | 100 % sur source > 4096 px                                 | Détails source/tuiles réels ou limite explicitement annoncée selon format      | Worker/renderer + physique      | F5       |
| PX03 | Buffer > 8 MiB à uploader                                  | Blocs admissibles, progression jusqu’au résultat, aucun relâchement du budget  | Renderer déterministe + release | F5       |
| PX04 | Image plus large qu’une page d’atlas                       | Chemin haute résolution adapté ; aucune allocation atlas impossible répétée    | Renderer                        | F5       |
| PX05 | Orientation EXIF, ICC, alpha, crop                         | Identiques entre preview, résolution écran et inspection                       | Worker + renderer               | F5       |
| PX06 | DPI change 1× → 2× pendant zoom                            | Caméra/ancrage stables, représentation adaptée sans flash                      | Tauri physique par OS           | F5/F6    |
| IN01 | Molette crantée sans modificateur                          | Zoom ancré au point sous le curseur                                            | Rust input + physique           | F6       |
| IN02 | Trackpad pan/pinch                                         | Pan naturel et zoom, aucun double événement ni conflit Ctrl                    | Tauri physique macOS            | F6       |
| IN03 | Souris haute résolution/deltas ambigus                     | Réglage explicite fonctionnel, pas de classification heuristique instable      | Physique                        | F6       |
| IN04 | Flèches pendant édition de note/recherche                  | Déplacement du caret seulement, photo immobile                                 | Navigateur + Tauri              | F6/F7/B2 |
| IN05 | Dialogue ouvert puis Échap                                 | Ferme le dialogue et restaure le focus, sans changer la photo derrière         | Navigateur + Tauri              | F6/F7    |
| IN06 | Réduction du mouvement activée                             | Aucune inertie/animation incompatible ; zoom/navigation restent utilisables    | Rust + navigateur + physique    | F6       |
| OS01 | Finder ouvre à froid                                       | La bonne image est reçue avant/après readiness sans perte                      | Bundle Tauri macOS local        | F3       |
| OS02 | Finder ouvre à chaud                                       | Même instance ou politique documentée ; demande consommée une seule fois       | Bundle Tauri macOS local        | F3       |
| OS03 | Explorer/arguments Windows à froid et à chaud              | Noms exacts et working directory appelant, une ouverture                       | Tauri Windows local             | F3       |
| OS04 | Deux ouvertures rapides pendant démarrage                  | Dernière intention active ; aucun affichage tardif de la première              | Runtime + Tauri                 | F3/F4    |
| OS05 | Déposer plusieurs fichiers                                 | Sélection explicite, sans ajout implicite de tous leurs dossiers               | Navigateur + Tauri              | F3       |
| OS06 | Déposer plusieurs dossiers ou dépôt mixte                  | Sources acceptées et rejets expliqués, aucun abandon silencieux du lot         | Navigateur + Tauri              | F3/G1    |
| OS07 | App suspendue/reprise et fenêtre occultée                  | Pas de scan parasite ; worker/renderer récupérés selon génération              | Tauri natif                     | F4/F5    |
| OS08 | Lancer sans fichier après une ancienne grande bibliothèque | Accueil/récents utilisables, aucun rescan global implicite                     | Tauri deux processus            | F3/F7    |

## 7. Grille spatiale et moodboards

| ID   | Scénario et action                                 | Résultat exigé                                                                    | Couche minimale               | Lot   |
| ---- | -------------------------------------------------- | --------------------------------------------------------------------------------- | ----------------------------- | ----- |
| GR01 | Cadrer tout un ensemble 10k/50k                    | Overview de tout l’ensemble, pas seulement les items résidents                    | Renderer + release            | G2    |
| GR02 | Pan vers une zone lointaine                        | Les bonnes images spatiales arrivent ; aucune dépendance à un ordre radial voisin | Rust spatial + Tauri          | G2    |
| GR03 | Modifier densité puis Photo → Grille               | Layout déterministe, actif révélé, caméra/ancre cohérentes                        | Rust + Tauri                  | G2    |
| GR04 | Select all/lasso au-delà de la page chargée        | Sélection logique correcte, payload borné                                         | Rust + Tauri                  | G2/B2 |
| GR05 | Coordonnées ±1e6 puis ±1e9                         | Picking/rendu/intersection concordent ; faux positifs index filtrés               | Rust + renderer               | G2/B1 |
| GR06 | Zoom min/max répété                                | Résidence plafonnée ; aucune fuite mémoire ni accumulation de previews            | Release soak                  | G2    |
| BD01 | Créer deux boards avec sources différentes         | Documents indépendants, noms/révisions/contenus corrects                          | SQLite + Tauri                | B1    |
| BD02 | Deux occurrences d’une même localisation           | Déplacer/rotater une occurrence ne change pas l’autre ; texture réutilisable      | SQLite + renderer             | B1/B2 |
| BD03 | Retirer source ou localisation                     | Node conservé ; manquant/relink ; original intact                                 | SQLite + Rust I/O             | B1    |
| BD04 | Migrer legacy contenant une position personnalisée | UUID/position/caméra préservés, requêtes legacy sans lignes dupliquées            | SQLite migration              | B1    |
| BD05 | Glisser un groupe de 100/1 000 éléments            | Mouvement natif ; un commit/Undo en fin de geste ; limites respectées             | Runtime + release             | B2    |
| BD06 | Grouper avec cycle ou parent d’un autre board      | Rejet atomique ; aucun graphe partiellement modifié                               | Rust + SQLite                 | B2    |
| BD07 | Ajouter/modifier une note avec flèches et Unicode  | Édition accessible, pas de navigation Photo accidentelle, texte sauvegardé        | Navigateur + Tauri            | B2    |
| BD08 | Rotation/crop d’instance                           | Géométrie source et occurrences sœurs intactes                                    | Rust + renderer               | B2    |
| BD09 | Undo/Redo puis redémarrage                         | Historique dans sa limite annoncée et composition restaurés                       | SQLite + Tauri deux processus | B2    |
| BD10 | Répéter même operationId après réponse perdue      | Opération appliquée une fois ; même résultat renvoyé                              | SQLite concurrence            | B2    |
| BD11 | Deux mutations avec même expectedRevision          | Une réussite et un conflit explicite, aucun lost update                           | SQLite concurrence            | B2    |
| BD12 | Crash avant/après commit de sauvegarde             | Ancien ou nouvel état entier ; état Enregistré jamais anticipé                    | SQLite fault + Tauri          | B2    |
| BD13 | Photo depuis board puis retour                     | Même occurrence, groupe, sélection et caméra                                      | Tauri                         | B3    |
| BD14 | Relier un fichier déplacé à nouveau                | Identité validée, node conservé et cache périmé invalidé                          | Rust I/O + Tauri              | B3    |
| BD15 | Supprimer un élément ou un board                   | Aucune suppression du fichier source ; comportement Undo/retrait documenté        | SQLite + Tauri                | B3    |
| BD16 | Notes et nœuds hors viewport                       | Pas de montage DOM de tout le board ; UI d’édition limitée à l’actif              | Navigateur + renderer         | B2/B3 |

## 8. Interface et accessibilité

| ID   | Scénario                                   | Résultat exigé                                                                            |
| ---- | ------------------------------------------ | ----------------------------------------------------------------------------------------- |
| UI01 | Premier lancement                          | Ouvrir image/dossier visibles ; Dossiers avant collections ; pas de vocabulaire technique |
| UI02 | Image seule et panneaux cachés             | Commandes récupérables au clavier ; aucun utilisateur bloqué                              |
| UI03 | Clair/sombre, tailles min et texte agrandi | Contrôles accessibles, noms lisibles, pas d’overflow empêchant l’action                   |
| UI04 | Tabulation et menus                        | Ordre logique, focus visible, retour à la commande d’origine                              |
| UI05 | Erreur image manquante/corrompue           | Cause utile sans chemin privé dans logs ; Suivante/retry utilisables                      |
| UI06 | Enregistrement board en échec              | État visible et reprise ; ne pas annoncer Enregistré avant commit                         |
| UI07 | VoiceOver macOS, Narrator/NVDA Windows     | Nom de l’actif, position et changements annoncés sans spam par frame                      |
| UI08 | Contrats publics testid                    | Anciens parcours conservés ; nouveaux testids sémantiques stables                         |

UI01–UI06 et UI08 : tests navigateur puis natifs si leur comportement dépend de la fenêtre/du viewport.
UI07 : vérification physique sur l’OS concerné. Axe seul ne ferme pas l’accessibilité du rendu natif.

## 9. Protocole des benchmarks métier

### 9.1 Scénarios distincts

1. `photo-open-running-cold` : app déjà ouverte, cache applicatif froid, source JPEG/HEIC 12–24 MP SSD ; preview utile.
2. `photo-app-cold-start` : processus fermé, démarrage complet jusqu’à bonne image ; ne pas mélanger avec le précédent.
3. `photo-next-gpu-ready` : coût du swap pour une cible prête GPU ; mesure la borne basse.
4. `photo-next-adaptive-stream` : 1 000 transitions à cadence contrôlée, seulement la fenêtre d’anticipation autorisée.
5. `photo-direction-reversal` : segments droite/gauche avec inversions et cadences différentes.
6. `photo-metadata-boundary` : passages répétés des limites de pagination.
7. `photo-low-memory` : budget réduit, saturation/éviction ; observer la qualité de dégradation.
8. `photo-heavy-formats` : grands PNG, RAW avec aperçu, HEIC et autres codecs, résultats par format/résolution.
9. `photo-external-volume` : disque externe lent et source indisponible ; même code, contexte explicitement distinct.
10. `photo-detail-100` : entrée à 100 %, tuiles/qualité source et mouvement dans les détails.
11. `grid-overview-and-reveal` : 10k/50k, Cadrer tout puis zone lointaine, aller-retour Photo.
12. `board-group-drag-and-save` : 100/1 000 nœuds, commit et réouverture ; mémoire et temps séparés.

### 9.2 Mesure reproductible

- Binaire optimisé construit depuis le SHA annoncé, configuration d’écran et alimentation fixes.
- Pour p99, viser au moins 1 000 transitions dans les scénarios de navigation ; publier le vrai nombre de samples,
  y compris si une collecte courte ne permet pas une conclusion robuste sur p99. Pas de percentile inventé.
- Pour ouvertures coûteuses, au moins 30 essais par configuration avec durée et dispersion ; annoncer cette limite.
- Conserver les échecs, timeout, frames vides et événements supprimés, pas seulement les frames réussies.
- Mesurer source demandée, preview prête et source présentée par identités synthétiques ; aucune image réelle dans JSON.
- Séparer cache applicatif froid du cache filesystem OS, qui n’est pas forcément vidé ; ne pas prétendre froid absolu.
- Rapports par OS et machine ; ne pas mélanger leurs distributions. Les concurrents suivent mêmes corpus/qualité/tri.
- Éviter une course où le test sait d’avance la prochaine cible et la précharge hors de la fenêtre normale.
- Distinguer soumission, acquittement disponible et apparition physique ; méthode enregistrée dans chaque rapport.
- Conserver p50/p95/p99/max, samples, durée, SHA, machine, RAM/VRAM et causes des échecs.

### 9.3 Critères de succès

Utiliser les objectifs du plan principal et tous les budgets historiques applicables. Une nouvelle cible rouge doit
rester rouge même si les anciens smoke budgets plus larges passent. Une optimisation n’est acceptée que si elle ne
dégrade pas qualité affichée, priorité utilisateur, consommation idle ou mémoire sous charge.

## 10. Commandes locales et conservation des preuves

Les commandes ci-dessous existent au SHA de référence ; vérifier `package.json` et le runner si le dépôt évolue.
Portly supervise chaque build/test/benchmark. Ses sous-processus bornés (Vite, WebDriver, worker) restent dans le groupe
du job, sans serveur persistant lancé à côté. Commencer par `portly status` et réutiliser les dépendances installées.

```sh
portly status

# Exécuter depuis le dépôt, avec Node 22 actif et Python/outils Rust préparés.
iv_job_id="$(portly temp 'npm run verify:local -- --profile fast' --path "$PWD" --timeout 30m)"
portly wait "$iv_job_id"

iv_job_id="$(portly temp 'npm run verify:local -- --profile quality' --path "$PWD" --timeout 30m)"
portly wait "$iv_job_id"

iv_job_id="$(portly temp 'npm run verify:local -- --profile native' --path "$PWD" --timeout 30m)"
portly wait "$iv_job_id"

# Définir INFINITE_VIEWER_BENCH_MACHINE avec un alias matériel non personnel avant ce job.
iv_job_id="$(portly temp 'npm run verify:local -- --profile performance' --path "$PWD" --timeout 30m)"
portly wait "$iv_job_id"
```

Vérifier que l’environnement requis est transmis au job avec `--env` si Portly ne l’hérite pas. Pour Node, sélectionner
une version compatible dans la commande supervisée si le shell Portly démarre autrement. Ne pas utiliser Node 26 pour
les E2E de référence. Sur Windows, utiliser le superviseur/protocole local disponible et documenté pour cet hôte ;
Portly décrit ici est macOS et sa disponibilité Windows ne doit pas être inventée. Si le dépôt impose Portly sans
alternative sur Windows, consigner cette limite d’outillage avant d’exécuter des commandes non conformes.

Commandes ciblées existantes : `npm run test:e2e:browser`, `npm run react:doctor`, `npm run lint`,
`npm run format:check`, `npm run typecheck`, `npm run cargo:fmt`, `npm run cargo:clippy`.
Les packages Cargo canoniques sont définis dans chaque `Cargo.toml` ; ne pas déduire leur nom du répertoire `atlas-*`.
Le profil quality complet comprend aussi d’autres outils/crates : son succès ne doit pas être affirmé si seulement
trois commandes ciblées ont été passées.

Pour une collecte React Doctor non interactive, utiliser `npm run react:doctor -- --json --no-score --yes
--json-out artifacts/<run>/react-doctor.json` dans le job Portly, en une seule ligne. Créer le dossier auparavant.
Le flag `--no-score` garde le diagnostic local ; le script simple ouvre un menu interactif sur un PTY. Un processus
arrêté dans ce menu ne constitue pas une validation terminée. Conserver sévérités, périmètre et code de sortie du
rapport structuré ; un code 0 au seuil « error » n’efface pas les avertissements.

Après chaque run, exécuter la sanitization et le contrôle d’artefacts. Archiver un rapport propre à ce run pour éviter
qu’un suivant l’écrase. La configuration JUnit navigateur actuelle utilise un nom de fichier unique pour plusieurs
specs : la passe de référence a affiché 33 tests réussis dans les logs, mais le JUnit final ne contient que les quatre
tests de la dernière spec. Préserver les logs expurgés et corriger la production de rapports par spec avec régression
avant d’utiliser le JUnit seul comme preuve exhaustive d’une nouvelle livraison.

Un code de sortie 0 avec zéro test n’est pas un passage. Une capture dans le navigateur ne remplace pas les Tauri E2E.
Un rapport avec `gitDirty: true` reste diagnostic ; seule une preuve éligible conforme au runner peut fermer un jalon.

## 11. Format du journal d’exécution

Pour chaque lot et chaque OS, conserver :

```text
Lot : F4
État : À faire / En cours / Implémenté / Vérifié macOS / Vérifié Windows / Bloqué
SHA et état de l’arbre : ...
Contrat modifié : ...
Fichiers : ...
Tests de matrice : NV01, NV06, NV07, NV09, NV10, NV11, NV12...
Commandes et codes de sortie : ...
Rapports expurgés : ...
Performance : méthode, baseline, nouveau rapport, différence, limites
Décision / risque restant : ...
Prochaine action concrète : ...
```

Les ports, PIDs et identifiants de jobs peuvent aider localement, mais ne remplacent ni SHA ni preuve comportementale.
Les rapports transmis ne contiennent ni chemins de bibliothèques, ni secrets, ni pixels source.
