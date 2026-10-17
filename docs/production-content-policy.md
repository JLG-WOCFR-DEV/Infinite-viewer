# Politique de contenu du frontend de production

La configuration de référence est `apps/desktop/src-tauri/tauri.conf.json`. Elle refuse les ressources
par défaut et autorise les besoins recensés dans le frontend. Tauri complète la politique des assets
embarqués avec ses empreintes et nonces ; cette modification automatique reste active.
[Mécanisme CSP de Tauri](https://v2.tauri.app/security/csp/).

| Ressource                                                          | Autorisation de production                                       | Besoin                                                                                                                                       |
| ------------------------------------------------------------------ | ---------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Scripts                                                            | Origine de l'application                                         | Modules et imports différés du build Vite ; pas de script inline ni d'évaluation de texte.                                                   |
| Styles                                                             | Origine de l'application et styles inline                        | Feuilles locales, injection StyleX et propriétés dynamiques de l'interface.                                                                  |
| Images                                                             | Origine de l'application, `ivthumb:`, `http://ivthumb.localhost` | Icônes embarquées et miniatures du protocole local ; la variante HTTP correspond à Windows.                                                  |
| Connexions                                                         | Origine de l’application, `ipc:`, `http://ipc.localhost`         | Transport IPC Tauri et préchargement de modules locaux par le mécanisme de secours Vite. Les requêtes métier réseau sont exécutées par Rust. |
| Polices                                                            | Origine de l'application                                         | Aucun fournisseur distant autorisé.                                                                                                          |
| Frames, objets, workers web, soumission de formulaire, URL de base | Refus                                                            | Aucun besoin actuel. Le worker média reste un processus natif.                                                                               |

L'autorisation inline concerne les styles et ne s'étend pas aux scripts. La retirer demanderait de
qualifier une autre stratégie d'injection StyleX et les styles des primitives d'interface. Elle ne doit
pas être remplacée par un assouplissement global de la politique.

`devCsp` ajoute les scripts inline nécessaires à Vite, les connexions de même origine et les WebSockets
locaux du port 1420. Les builds embarqués utilisent `csp` ; ces autorisations de développement ne doivent
pas être copiées dans la politique de production.
[Distinction entre `csp` et `devCsp`](https://v2.tauri.app/reference/config/#securityconfig).

## Permissions Tauri

La capability `default`, réservée à la fenêtre locale `main`, contient uniquement
`core:event:allow-listen` et `core:event:allow-unlisten`. Le frontend consomme les événements natifs et
libère ses abonnements. Les dialogues de fichiers sont ouverts depuis les commandes Rust existantes.
Les droits d'observation et d'activation supplémentaires de WebDriver restent dans la configuration E2E.

Cette liste restreint les commandes de plugins accessibles à JavaScript. Les commandes applicatives
conservent leurs validations dans Rust ; cette modification ne crée pas de manifeste ACL pour toutes
les commandes métier. Les canaux internes Tauri ont également leur mécanisme propre.

## Vérification et limites

`production-capability-tests.rs` utilise le même contexte généré que l'application : écoute et
désabonnement autorisés dans `main`, refus pour une autre fenêtre et une origine distante, refus des
commandes de plugins inutilisées recensées. Aucun système de fenêtres n'est lancé par ces tests.

Le scénario navigateur `production-csp.e2e.ts` compile le véritable frontend en mode production, puis
le sert avec la politique lue dans la configuration. Il vérifie les règles StyleX, les préférences
différées et les deux thèmes, ainsi que le refus des scripts inline, de l'évaluation de texte, des
scripts externes, des connexions et des images d'une seconde origine locale. Un cas supplémentaire désactive le support `modulepreload` pour exercer le `fetch` de secours du bundle réel ; tous les préchargements locaux doivent aboutir sans violation CSP. Le serveur témoin doit
recevoir zéro requête. Le script qui tente l'évaluation est chargé normalement par la page : une
évaluation lancée directement par WebDriver peut bénéficier de privilèges particuliers.

Ces preuves navigateur ne qualifient pas la livraison `ivthumb`, l'IPC ni l'application réelle de la
politique par WKWebView. La recette native macOS sur un binaire reconstruit reste nécessaire, puis la
recette Windows sur son hôte avant distribution. Le paquet signé et notarisé reste une étape distincte.
