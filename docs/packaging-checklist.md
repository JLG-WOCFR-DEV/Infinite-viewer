# Checklist packaging — préparation uniquement

Le packaging n’est pas activé. Cette checklist évite de confondre un build de développement avec une application
distribuable et fixe les décisions nécessaires avant de modifier `bundle.active`.

## Décisions bloquantes

- [x] licence du projet : [MIT](../LICENSE), choisie le 16 octobre 2026 ;
- [ ] licences et notices du contenu réellement embarqué validées ;
- [ ] nom éditeur, nom produit et identifiants bundle/package définitifs ;
- [ ] politique de migration depuis les identifiants et dossiers transitoires Atlas ;
- [ ] icônes finales et droits associés ;
- [x] première livraison : macOS Apple Silicon par DMG signé et notarisé ;
- [ ] versions minimales macOS et Windows ; architecture et canal Windows à qualifier ensuite ;
- [ ] accès effectif au certificat Apple Developer ID et au profil de notarisation confirmé ; secrets conservés hors dépôt ;
- [ ] certificat de signature Windows et stratégie MSIX/MSI/NSIS décidés ;
- [ ] politique d’update, rollback et compatibilité de schéma catalogue.

## Durcissement commun

- [ ] `bundle.active` activé seulement dans une configuration de release dédiée ;
- [ ] CSP non nulle, minimale et testée avec StyleX/Base UI/Tauri ;
- [ ] capabilities Tauri réduites aux commandes réellement exposées ;
- [ ] aucune permission capture dans Infinite Viewer ; Capture possède une identité séparée ;
- [ ] WebDriver, fixtures, fake backends et endpoints de test absents du bundle production ;
- [ ] audit `cargo-deny`, `cargo-audit`, `npm audit`, licences et SBOM attachés au SHA ;
- [ ] logs/crash reports assainis : aucun token, chemin de bibliothèque ou contenu image ;
- [ ] test d’installation, premier lancement, upgrade, rollback et désinstallation ;
- [ ] catalogue, cache utile et préférences conservés ou supprimés selon une politique explicite.

## macOS

- [x] cible initiale arm64 décidée ;
- [ ] paquet arm64 installé et mesuré ;
- [ ] entitlements minimaux inspectés dans l’artefact signé ;
- [ ] hardened runtime, signature récursive et notarisation validés ;
- [ ] DMG/PKG vérifié sur une machine propre avec Gatekeeper ;
- [ ] prompts TCC attribués à l’identité finale ; un changement d’identité invalide la preuve ;
- [ ] veille/reprise, écrans Retina/non-Retina et VoiceOver inclus dans la matrice.

## Windows

- [ ] x64 puis arm64 selon décision produit ;
- [ ] identité package stable avant les capacités WGC avancées ;
- [ ] manifeste et capabilities extraits de l’artefact puis comparés à l’allowlist ;
- [ ] SmartScreen/signature vérifiés sur une VM propre ;
- [ ] install/upgrade/uninstall sans verrou résiduel du worker ou de SQLite ;
- [ ] 100/150/200 % DPI, Narrator et NVDA inclus dans la matrice.

## Porte d’activation

La modification de `bundle.active`, de la CSP ou des identifiants n’est autorisée que lorsque les décisions bloquantes
sont cochées et qu’un plan de rollback est attaché. Sans certificats, seule une release interne explicitement non
signée peut être produite ; elle ne doit pas être présentée comme distribuable.
