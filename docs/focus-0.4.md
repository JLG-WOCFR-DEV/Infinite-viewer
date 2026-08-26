# Atlas Focus 0.4

> Jalon source : Focus progressif, navigation globale, mutations batch, crop transactionnel, accessibilité virtuelle, reprise du worker, maintenance du cache et fondation Rust Capture/HDR.

## Mode Focus

- Entrée par double-clic, `Entrée`, toolbar ou command palette.
- Sortie par `Échap` ou toolbar avec restauration de la caméra Browse précédente.
- Le renderer ne conserve visible que l'asset actif et ajuste la caméra à ses limites crop-aware.
- La représentation 160 px apparaît immédiatement lorsqu'elle est disponible.
- Une preview 640 px est demandée avec priorité `focus` et remplace progressivement la miniature.
- Les clés d'atlas incluent la LOD : la version 160 px reste disponible pendant le chargement de la 640 px.
- Les previews 640 px sont libérées en quittant Focus ; la résidence Browse 160 px reste intacte.

## Navigation globale

- Flèches gauche/droite et haut/bas : image précédente/suivante.
- `Home` et `End` : première/dernière image du catalogue.
- La navigation n'est pas limitée aux 512–1 024 assets de la fenêtre Grid résidente.
- Une micro-page SQLite de cinq assets est chargée autour de la cible lorsque celle-ci n'est pas déjà en mémoire.
- Un compteur de génération rejette toute réponse devenue obsolète pendant une navigation rapide.
- L'asset actif hors fenêtre Browse devient résident dans la scène native sans modifier la fenêtre virtuelle Grid.
- Les voisins immédiats sont préchargés en 160 et 640 px avec priorité `predicted`. Leur 640 px peut être écrit dans le cache disque sans conserver de slot GPU avant activation.

## Sélection et mutations batch

- Note, favori, label et rotation 90° s'appliquent à toute la sélection ordonnée.
- Une commande Tauri unique couvre chaque lot.
- SQLite exécute une transaction atomique : une erreur annule l'ensemble du lot.
- Les résultats de géométrie sont retournés dans l'ordre de la sélection.
- Le crop reste volontairement limité à l'image active.

## Crop transactionnel

- Les ratios Original, 1:1, 4:5, 3:2 et 16:9 créent un draft local.
- Le viewport applique immédiatement le crop à la texture déjà chargée.
- `Appliquer` ou `Entrée` persiste la géométrie et incrémente la révision.
- `Annuler` ou `Échap` restaure l'état précédent sans mutation SQLite ni invalidation de cache.
- La rotation est verrouillée pendant une session de crop afin de préserver un ordre de transformation non ambigu.
- Les poignées directes, le crop libre et le redressement fin restent à implémenter.

## Accessibilité virtuelle

- Rust produit un snapshot sémantique borné à 256 nœuds.
- L'asset focalisé et la sélection sont prioritaires, suivis des éléments réellement visibles.
- React expose un `listbox` avec `aria-activedescendant`, `aria-posinset` et `aria-setsize`.
- Aucun composant DOM n'est créé pour les milliers d'assets hors viewport.
- Chrome Axe couvre automatiquement le chrome React. Sur Windows au SHA `722e09a`, le WebView2 natif relie une
  navigation `ArrowRight` en Focus 10k au nœud `aria-activedescendant` sélectionné en position 514/10 000, sous le
  `listbox` qui conserve le focus. La validation humaine VoiceOver, Narrator et NVDA reste à réaliser sur machines
  cibles ; l'automatisation DOM ne la remplace pas.

## Résilience du worker média

- Chaque lancement possède une génération monotone et un répertoire de leases verrouillé.
- Les événements d'une ancienne génération sont rejetés.
- Handshake bloqué, heartbeat figé ou sortie du processus déclenchent un redémarrage automatique.
- Backoff borné de 250 ms à 4 s, six tentatives consécutives maximum.
- Les trous de séquence d'événements provoquent une reconstruction du scheduler frontend.
- Les sessions de leases orphelines sont supprimées seulement lorsque leur verrou exclusif peut être acquis.

## Cycle de vie du cache

- Budget initial : 2 Gio de blobs uniques.
- Réconciliation au démarrage entre SQLite et le système de fichiers.
- Suppression des références absentes ou incohérentes.
- Groupement des références partageant le même blob physique.
- Éviction LRU persistante par blob, pas par ligne SQLite.
- Période de grâce d'une heure pour les fichiers non encore référencés.
- Nettoyage des répertoires vides.

## Fondation Capture/HDR en Rust

Cette tranche ne construit pas encore une seconde application. Elle ajoute des contrats indépendants, non reliés au binaire Atlas :

- `atlas-color-core` : description colorimétrique, RGBA16F et tone mapping de référence ;
- `atlas-capture-core` : écrans, cibles, coordonnées physiques, intentions SDR/HDR et leases internes sans handle IPC ;
- `atlas-delivery-core` : artefacts SDR/HDR/projet et machine d'état de livraison ;
- `atlas-hdr-lab` : rapport synthétique 4K FP16 avec valeurs supérieures au blanc SDR.

Aucun code de MacShot, Flameshot ou d'un SDK AGPL/GPL n'est intégré. ScreenCaptureKit, Windows Graphics Capture, pCloud, S3/R2 et Filen restent des étapes ultérieures après compilation et validation du laboratoire.

## Validation disponible

```bash
npm run validate:local
npm run doctor
```

La validation locale est structurelle et comportementale hors ligne. Elle ne remplace pas :

```bash
npm install
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Aucun binaire, résultat GPU, débit HDR, frame time ou comportement trackpad n'est revendiqué depuis cet environnement.
