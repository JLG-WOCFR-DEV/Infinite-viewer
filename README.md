<!-- readme-explicatif-fr -->

# Infinite Viewer · Voir, capturer et renommer des images

Explorer une bibliothèque locale, comparer des fichiers, préparer des captures et simuler des renommages en lots.

*Version documentée sur la branche `main`, révision `1ce04b7b`.*

![Version web de l’interface de développement d’Infinite Viewer.](docs/readme/01-apercu.webp)

*Version web de l’interface de développement d’Infinite Viewer.* [Source](https://github.com/JLG-WOCFR-DEV/Infinite-viewer/blob/1ce04b7b888196b50708d866d2fa586457bcb003/apps/desktop/index.html)

## L’idée centrale

Le décodage média, la géométrie de l’espace de consultation et l’interface de décision sont découplés. Un renommage se comprend comme une liste de couples ancien et nouveau nom à contrôler avant exécution.

## Suivre le code

- [`apps/desktop/src/geometry-model.ts`](https://github.com/JLG-WOCFR-DEV/Infinite-viewer/blob/1ce04b7b888196b50708d866d2fa586457bcb003/apps/desktop/src/geometry-model.ts)
- [`crates/media-worker/src/codec.rs`](https://github.com/JLG-WOCFR-DEV/Infinite-viewer/blob/1ce04b7b888196b50708d866d2fa586457bcb003/crates/media-worker/src/codec.rs)
- [`crates/media-worker/src/runtime.rs`](https://github.com/JLG-WOCFR-DEV/Infinite-viewer/blob/1ce04b7b888196b50708d866d2fa586457bcb003/crates/media-worker/src/runtime.rs)
- [`apps/desktop/src-tauri/src/main.rs`](https://github.com/JLG-WOCFR-DEV/Infinite-viewer/blob/1ce04b7b888196b50708d866d2fa586457bcb003/apps/desktop/src-tauri/src/main.rs)

## Stack technique

Rust, Tauri, React, TypeScript et modules de rendu wgpu et de traitement média natif.

## Essayer

Utiliser un dossier d’images de test. Comparer quelques vues, puis examiner l’aperçu du renommage avant toute application.

## Pour aller plus loin

- [Guide d’origine](README-GUIDE.md)
- [Tutoriel Nodevember de yapitw, modèle éditorial](https://github.com/yapitw/nodevember/blob/main/2026/day02-furniture-v3-corner/tutorial/README.md)
