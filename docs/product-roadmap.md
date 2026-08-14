# Infinite Viewer — roadmap produit vivante

> Mise à jour : 9 août 2026
>
> Statut : document d’exécution actif
>
> Historique : l’ancienne [roadmap Atlas](roadmap.md) reste consultable pour ses recherches techniques, mais ses
> statuts et son calendrier ne décrivent plus l’état courant.

La [roadmap d’exécution détaillée](execution-roadmap.md) affecte chaque lot à Luna, Terra ou Sol, chiffre son effort,
ses dépendances, son critère de sortie et les preuves attendues.

## 1. Cap produit

Infinite Viewer doit relier trois outils sans devenir une suite monolithique :

1. un viewer local capable de rester fluide sur de grandes bibliothèques ;
2. un outil de capture rapide et natif sur macOS comme sur Windows ;
3. un moteur de renommage sûr, explicable et réversible, avec assistance IA optionnelle.

Le flux cible est simple : capturer ou importer, parcourir, sélectionner, annoter, nommer, puis copier, exporter ou
partager. Chaque étape doit rester utilisable hors ligne pour les fonctions principales.

## 2. Principes non négociables

- **Image d’abord.** L’interface Quiet Gallery reste discrète, dense et sans décoration gratuite.
- **Une surface, pas une mosaïque de cartes.** Les listes et palettes restent plates : aucune bordure ni fond au repos
  par ligne, et au plus un élément interactif porte le fond actif à un instant donné.
- **Rust dans le chemin critique.** Caméra, culling, picking, LOD, rendu, codecs et traitements lourds ne migrent pas
  dans React.
- **IPC sémantique.** Aucun pixel, aucune image base64 et aucun état caméra par frame ne traverse Tauri.
- **Cœurs partagés, plateformes assumées.** Les modèles et algorithmes stables sont communs ; la capture, les entrées,
  les permissions, la fenêtre et le packaging peuvent diverger entre macOS et Windows.
- **Originaux protégés.** Les transformations restent non destructives. Un renommage ou déplacement réel demande un
  aperçu, une confirmation et un journal permettant la reprise ou l’annulation.
- **Local-first et privé par défaut.** L’IA distante, la télémétrie et le partage cloud sont optionnels et explicites.
- **Les performances se prouvent.** Une impression de fluidité ou une moyenne FPS ne remplace pas p50, p95, p99,
  maximum, mémoire, durée, machine et commit.

## 3. État de départ

| Domaine            | État réel                                                | Frontière actuelle                                                 |
| ------------------ | -------------------------------------------------------- | ------------------------------------------------------------------ |
| Viewer             | E2E Tauri macOS 10k, GPU/IPC/worker et Focus verts       | même commit à prouver localement sur Windows, mixed-DPI à valider  |
| Catalogue et média | SQLite, scan JPEG/PNG, worker et cache testés localement | corpus réel, erreurs de fichiers et pression mémoire à éprouver    |
| Capture            | contrats Rust et laboratoire HDR synthétique             | aucun backend ScreenCaptureKit ou Windows Graphics Capture         |
| Annotation         | intention architecturale seulement                       | aucun document ni outil utilisateur                                |
| Renommage          | rename + Undo confirmés, lineage durable et preuve macOS | UI d’historique, diagnostics, chaos/NTFS Windows et Magika restent |
| IA                 | non implémentée                                          | aucune donnée utilisateur ne doit quitter la machine implicitement |
| Distribution       | non implémentée                                          | bundle, signature, notarisation, installateur et updater absents   |

Le détail et les risques de reprise sont consignés dans l’[audit du 9 août 2026](audit-2026-08-09.md).

## 4. Ordre d’exécution

### Phase 0 — Baseline fiable

**Objectif :** transformer le snapshot déplacé en dépôt reproductible et mesurable avant d’ajouter des fonctions.

Avancement au 9 août 2026 :

- acquis : dépôt Git privé, lockfiles, Python 3.12 déclaré, garde de publication des crates et gates locales vertes ;
- acquis : surface GPU, IPC et worker exercés historiquement sur macOS et Windows ;
- acquis sur l’hôte macOS : benchmark synthétique optimisé et attaché au commit de stabilisation ;
- restant : reproduire la preuve native localement sur le même commit macOS/Windows, fixer l’identité interne
  définitive, la licence, le corpus réel, les mesures longue durée et éventuellement récupérer l’historique antérieur au
  déplacement.

Travail :

- initialiser Git et publier un dépôt privé `Infinite-viewer` ;
- retrouver l’historique d’origine si un bundle ou un ancien `.git` existe encore ;
- effectuer le rebranding ciblé Atlas → Infinite Viewer sans renommer les concepts techniques d’atlas GPU ;
- décider de la licence et interdire la publication accidentelle des crates internes ;
- figer npm et Cargo avec des lockfiles vérifiés ;
- déclarer la version de Python et les dépendances des validateurs ;
- faire passer formatage, lint, types, tests Rust/TypeScript et E2E navigateur ;
- compiler le shell Tauri sur macOS Apple Silicon et Windows x64 ;
- produire une première baseline de benchmark optimisée et identifiable ;
- réconcilier README, statut d’implémentation, ADR et preuves réellement disponibles.

**Porte de sortie :** clone neuf reproductible, profils locaux verts sur le même commit macOS/Windows, lancement natif
sur les deux OS, aucune revendication non mesurée et aucun secret ou chemin personnel dans les artefacts.

### Phase 1 — Viewer 0.1 utilisable

**Objectif :** livrer d’abord un viewer local fiable avant d’élargir la surface produit.

Périmètre :

- ouverture d’un dossier (sélecteur natif **et** glisser-déposer du dossier sur la fenêtre) et indexation incrémentale JPEG/PNG ;
- grille virtuelle fluide, mode Focus et navigation clavier/trackpad ;
- sélection simple, multiple et par plage ;
- favoris, notes, labels et métadonnées essentielles ;
- rotation, crop et redressement non destructifs avec Apply/Cancel ;
- previews progressives, cache persistant et reprise du worker ;
- recherche FTS minimale et gestion correcte des fichiers manquants ou invalides ;
- thèmes clair/sombre et parcours principal accessible au clavier.

Validation :

- corpus fonctionnel avec orientations EXIF, doublons, fichiers tronqués et sources modifiées pendant le décodage ;
- corpus de charge d’au moins 10 000 images, cache froid et chaud ;
- E2E natif macOS/Windows pour fenêtre, WebView, IPC et worker ;
- rapports p50/p95/p99, RAM et cache sur des machines nommées ;
- aucune dépendance au DOM ou à React dans la boucle de rendu.

**Porte de sortie :** le parcours dossier → grille → Focus → classement → transformation fonctionne après redémarrage
sur les deux plateformes et respecte les budgets acceptés.

### Phase 2 — Organisation et renommage sûr

**Objectif :** faire du renommage une fonction de gestion de bibliothèque, pas une commande destructive opportuniste.

Périmètre déterministe :

- modèles de nom fondés sur date, séquence, dossier, dimensions, EXIF et métadonnées utilisateur ;
- aperçu complet avant mutation, validation des caractères par OS et détection des collisions ;
- opération transactionnelle entre filesystem et catalogue avec journal de reprise ;
- annulation lorsque le fichier n’a pas été modifié par un tiers ;
- traitement par lots borné, annulable et sans blocage du viewport ;
- prise en compte des différences de casse, noms réservés et sémantique de renommage macOS/Windows.

Enrichissement local :

- OCR optionnel pour extraire du texte utile ;
- [Google Magika](https://github.com/google/magika) pour identifier le type réel du fichier, contrôler une extension ou
  choisir un décodeur ;
- propositions de noms par règles avant toute IA générative.

Assistance IA éventuelle :

- suggestions issues d’un modèle vision distinct de Magika ;
- backend local privilégié, backend distant uniquement après consentement explicite ;
- aucune application automatique : score, origine de la suggestion, aperçu et confirmation obligatoires ;
- conservation du nom précédent et exclusion possible de dossiers sensibles.

**Porte de sortie :** crash, collision, annulation ou redémarrage ne laissent ni catalogue incohérent ni fichier perdu.

### Phase 3 — Capture native 0.1

**Objectif :** obtenir une capture aussi immédiate qu’un outil dédié sans contaminer le viewer avec ses permissions.

Architecture :

- exécutable ou helper Capture séparé, conformément à l’[ADR-0013](adr/0013-rust-first-capture-sibling.md) ;
- `capture-core`, couleur, géométrie et export partagés seulement lorsque leurs contrats sont stables ;
- ScreenCaptureKit et primitives macOS d’un côté ;
- Windows Graphics Capture, D3D11 et primitives Windows de l’autre ;
- aucune obligation de symétrie interne si le comportement utilisateur reste cohérent.

Vertical slice :

- raccourci global et gestion explicite des permissions ;
- capture écran, fenêtre et région sur configurations multi-écrans/multi-DPI ;
- copie presse-papiers et sauvegarde locale atomique ;
- overlay de sélection réactif et navigation clavier ;
- document d’annotation non destructif : flèche, rectangle, texte, surlignage, crop et redaction sûre ;
- export aplati, historique récent et ouverture immédiate dans le viewer ;
- SDR d’abord ; HDR seulement après preuve de bout en bout sur matériel compatible.

**Porte de sortie :** capture fiable après veille/reprise, déplacement entre écrans et changement de DPI, sans frame 8
bits cachée dans le chemin HDR et avec tests natifs propres à chaque OS.

### Phase 4 — Flux unifié

**Objectif :** relier viewer, capture et renommage sans fusionner leurs boucles critiques ni leurs permissions.

- inbox locale des captures ;
- ouverture de la capture ou de son projet d’annotation dans le viewer ;
- classement, recherche et renommage immédiats ;
- export local et presse-papiers comme chemins principaux ;
- livraison distante optionnelle derrière des adaptateurs bornés et un stockage de secrets système ;
- bases de données et permissions séparées lorsque la séparation réduit le risque.

**Porte de sortie :** le parcours raccourci → capture → annotation → nom → retrouver reste rapide, récupérable et
compréhensible sans compte cloud.

### Phase 5 — Release macOS et Windows

**Objectif :** transformer les vertical slices validées en produit installable et maintenable.

- bundle Tauri actif et identifiants définitifs ;
- signature, notarisation et DMG sur macOS ;
- signature et installateur sur Windows ;
- politique de mise à jour et rollback ;
- tests d’installation, migration, désinstallation et conservation des données ;
- VoiceOver, Narrator et NVDA ;
- audit licences, dépendances, permissions, stockage de secrets et redaction ;
- rapports de crash locaux ou opt-in, sans chemin de bibliothèque ni contenu utilisateur ;
- budgets de démarrage, mémoire, fluidité, énergie et taille de distribution.

**Porte de sortie :** une release candidate signée passe le corpus fonctionnel, la matrice native, les budgets et le
plan de récupération sur macOS et Windows.

## 5. Priorité courante

```text
Maintenant  Phase 0 — baseline fiable et rebranding
Ensuite     Phase 1 — viewer validé sur matériel réel
Puis        Phase 2 — renommage sûr
En parallèle après stabilisation des contrats
             Phase 3 — capture native macOS et Windows
Enfin       Phases 4–5 — flux unifié et distribution
```

La capture peut avancer en parallèle du renommage après la Phase 0, mais ni l’une ni l’autre ne doit retarder la preuve
du viewer existant.

## 6. Règles de décision

- Une fonction marquée « présente en source » n’est pas « terminée » sans compilation et test sur sa plateforme.
- Une optimisation sans rapport reproductible ne modifie pas un budget.
- Une abstraction multiplateforme qui ajoute de la latence ou empêche une API native doit être remplacée par deux
  implémentations derrière un contrat étroit.
- Une suggestion IA ne doit jamais devenir une mutation silencieuse de fichiers.
- Une fonction cloud ne bloque pas le viewer, la capture, le renommage ou l’export local.
- Toute modification de fenêtre, WebView, IPC, worker ou permission exige une preuve E2E native.
- Toute mutation de catalogue ou filesystem exige un test de reprise au plus bas niveau utile.
