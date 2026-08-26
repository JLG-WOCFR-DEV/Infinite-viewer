# ADR-0030 — Processus, permissions et frontières de Capture 0.1

- **Statut :** accepté
- **Date :** 2026-08-12
- **Périmètre :** version interne non signée macOS et Windows

## Contexte

Infinite Viewer doit proposer une première capture d'écran, de fenêtre et de région sans importer dans le viewer les
permissions, les boucles d'événements ou les handles graphiques propres à ScreenCaptureKit et Windows Graphics
Capture. Le laboratoire HDR et `atlas-capture-core` décrivent déjà des formats et de la géométrie, mais ils ne
constituent ni un backend natif ni une frontière de sécurité suffisante.

Les deux plateformes ont des modèles différents : macOS expose les contenus partageables et les captures fixes via
ScreenCaptureKit, tandis que Windows Graphics Capture fournit un picker et un frame pool D3D11. Une abstraction qui
ferait croire que permission, sélection, coordonnées et durée de vie d'une frame sont identiques créerait des erreurs
de sécurité et de géométrie.

## Décision

### Processus et activation

1. Capture est une application sœur distincte du binaire Viewer. Le package Viewer ne demande aucune permission de
   capture et ne charge aucun framework de capture.
2. Le runtime Capture démarre uniquement après une action explicite de l'utilisateur. Aucun démarrage au login,
   raccourci global ou demande de permission implicite n'appartient à la tranche 0.1.
3. Un seul runtime Capture possède les ressources natives, la session active et le registre borné de frames. Les
   appels concurrents sont sérialisés ; une seconde demande reçoit `busy` ou remplace explicitement une sélection qui
   n'a pas encore capturé.
4. L'arrêt ferme l'admission, annule la sélection ou capture active, libère les frames et attend la terminaison du
   backend. Aucun helper détaché n'est supposé survivre à l'application.

### Permissions et sélection

1. macOS 14 ou plus récent utilise ScreenCaptureKit. Le choix explicite privilégie `SCContentSharingPicker` ;
   `SCShareableContent` sert à construire et revalider les filtres, puis `SCScreenshotManager` produit une capture
   fixe. `SCStream` est réservé à un besoin de compatibilité ou de flux continu prouvé par mesure. Le refus TCC est un
   état utilisateur normal, jamais une panne générique.
2. Windows 10 version 1903 ou plus récente commence par `GraphicsCapturePicker`. Le frame pool est free-threaded et
   borné. La sélection
   programmatique par HWND ou moniteur reste désactivée tant que son consentement, son identité et ses capacités ne
   sont pas prouvés sur le package interne.
3. Les sources natives sont conservées dans un registre par génération. L'UI et les messages interprocessus ne
   manipulent que des UUID opaques à durée de vie courte ; aucun identifiant de fenêtre, display natif, pointeur,
   IOSurface, handle D3D11 ou titre de fenêtre n'est une capability persistante.
4. Une source disparue, redimensionnée ou remplacée entre sélection et capture produit `sourceChanged` ou
   `sourceUnavailable`. Le runtime ne choisit jamais silencieusement une autre fenêtre ou un autre écran.

### Géométrie et formats

1. Les coordonnées de bureau physiques, coordonnées locales d'écran et coordonnées logiques UI sont des types
   distincts. Toute conversion porte le facteur d'échelle et vérifie les débordements.
2. La région 0.1 est locale à un seul écran. Une sélection chevauchant plusieurs écrans est refusée explicitement ;
   la composition multi-écrans est un jalon ultérieur.
3. La sortie 0.1 est SDR BGRA8 prémultipliée avec espace couleur explicite. Aucune conversion HDR vers 8 bits ne peut
   être implicite. La capture HDR reste séparée de la porte 0.1.
4. Les dimensions, pixels, stride et mémoire totale sont bornés avant allocation. Une frame vide, partielle ou dont
   la taille change sans nouvelle génération est rejetée.

### Frames, IPC et publication

1. Une frame native est un lease RAII non clonable et non sérialisable. Elle reste dans le runtime Capture jusqu'à
   sa copie vers le presse-papiers ou son encodage.
2. Aucun pixel, base64, chemin natif, handle ou identifiant de source plateforme ne traverse une commande Tauri ou le
   DOM. Les réponses UI se limitent à des états, UUID opaques et compteurs bornés.
3. L'enregistrement écrit un fichier temporaire sibling sur le volume destination, flush les données, publie par
   renommage atomique sans écrasement, puis nettoie ou récupère le temporaire. Le presse-papiers reçoit une
   représentation PNG et, lorsque la plateforme l'exige, une représentation bitmap native dont la durée de vie est
   prouvée après fermeture de la fenêtre Capture.
4. Le Viewer découvre une capture uniquement après publication atomique, via un artefact/inbox local et une identité
   de fichier native. Il ne reçoit jamais la frame en mémoire.

### Erreurs et observabilité

Les codes publics sont fermés et expurgés : `permissionRequired`, `permissionDenied`, `cancelled`, `busy`,
`sourceUnavailable`, `sourceChanged`, `unsupported`, `resourceLimit`, `saveConflict`, `clipboardUnavailable` et
`internal`. Les erreurs, traces et rapports de performance ne contiennent ni titre de fenêtre, ni chemin utilisateur,
ni pixels. Les détails OS restent dans un compteur ou code numérique privé et borné.

## Machine d'état 0.1

```text
disabled -> idle -> selecting -> capturing -> publishing -> completed
                 \-> cancelled    \-> failed      \-> failed
idle/selecting/capturing/publishing -> shuttingDown -> stopped
```

Chaque transition est monotone et liée à un `capture_id` UUID. Une callback d'une ancienne génération ne peut ni
publier un fichier ni modifier le presse-papiers.

## Preuves requises avant activation

- tests purs des transitions, bornes, coordonnées et générations ;
- tests natifs du refus de permission, annulation, disparition/redimensionnement de source et arrêt actif ;
- E2E macOS et Windows : écran, fenêtre, région mono-écran, sauvegarde atomique, conflit sans écrasement et
  presse-papiers persistant ;
- veille/reprise, hot-plug, DPI/scale et coordonnées de bureau négatives ;
- rapports release JSON p50/p95/p99/max, nombre d'échantillons, durée, SHA et identité machine pour
  raccourci/action vers overlay puis validation vers fichier/presse-papiers ;
- validation récursive qu'aucun chemin, titre, handle ou octet image n'apparaît dans IPC, DOM ou artefacts de test.

## Conséquences

- Le premier backend fonctionnel peut rester non signé et lancé localement ; signature et notarisation sont hors
  périmètre, mais cela ne permet pas de déplacer les permissions dans le Viewer.
- Les backends macOS et Windows sont des crates feuilles avec leurs propres tests et exceptions `unsafe` locales et
  documentées. Le lint global n'est pas relâché.
- Annotation avancée, capture multi-écrans composée, raccourci global et HDR n'empêchent pas la porte Capture 0.1.
- Tant que les E2E natifs ne sont pas verts sur un OS, aucune documentation ne prétend que la capture y est livrée.
