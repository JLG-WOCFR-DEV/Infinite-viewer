# ADR-0013 — Application Capture sœur, fondation Rust-first

- **Statut :** accepté
- **Date :** 2026-08-07

## Contexte

Atlas doit rester la tranche produit principale. Une seconde application de capture HDR peut néanmoins partager plusieurs fondations utiles : colorimétrie, surface wgpu, géométrie, OCR, export et livraison distante.

Les projets MacShot, Flameshot, Shottr, RapidRAW et ViewSkater sont étudiés comme références de comportements, de couverture fonctionnelle et de pièges d’architecture. Leur langage, leur framework ou leur licence ne déterminent pas notre implémentation.

## Décision

1. Le cœur commun reste écrit en **Rust**.
2. Atlas et Capture sont deux applications et deux packages distincts.
3. Les pipelines de scène restent séparés : `atlas-renderer` n’est pas le document d’annotation.
4. Les briques communes sont extraites seulement lorsqu’elles ont un contrat stable : `color-core`, `capture-core`, `delivery-core`, puis `surface-host`, OCR et export.
5. Le premier livrable Capture est un laboratoire synthétique. Aucun backend macOS ou Windows n’est prétendu fonctionnel avant validation sur matériel réel.
6. Aucun code GPL/AGPL des références n’est copié dans le produit. Les références servent à identifier des fonctionnalités, des cas limites et des erreurs à éviter.

## Conséquences

- Le pipeline HDR peut améliorer à la fois Atlas et Capture.
- Les permissions de capture ne contaminent pas le package Atlas.
- Le workspace s’agrandit, mais les crates Capture n’entrent pas dans le graphe de dépendances du binaire Atlas.
- La capture native reste entièrement spécifique à ScreenCaptureKit et Windows Graphics Capture.
- Les fournisseurs pCloud, S3/R2 et Filen seront des adaptateurs séparés au-dessus de `delivery-core`.
