# Checklist packaging — préparation uniquement

Le packaging n’est pas activé. Cette checklist évite de confondre un build de développement avec une application
distribuable et fixe les décisions nécessaires avant de modifier `bundle.active`.

## Décisions bloquantes

- [ ] licence et notices validées ; `UNLICENSED` reste l’état courant ;
- [ ] nom éditeur, nom produit et identifiants bundle/package définitifs ;
- [ ] politique de migration depuis les identifiants et dossiers transitoires Atlas ;
- [ ] icônes finales et droits associés ;
- [ ] versions minimales macOS et Windows, architectures et canal de distribution ;
- [ ] certificat Apple Developer ID, profil/notarisation et secrets CI fournis hors dépôt ;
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

- [ ] bundle universel ou matrice arm64/x86_64 décidée et mesurée ;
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
