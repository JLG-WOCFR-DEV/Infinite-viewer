# Transmission à Grok — Infinite Viewer

Date : 8 septembre 2026. Type : **handoff de plan d’implémentation**, pas livraison d’une fonctionnalité achevée.
Code de référence : `7622abb01bc7a949e00fb35f3f43e329cb1c2911`.

## Quand transmettre

Le dossier est prêt à transmettre pour commencer l’implémentation. La baseline navigateur de cette
passe est verte dans les logs : **33 tests réussis, 2 specs, code de sortie 0**, sous Node 22.23.2 et Chrome
152.0.7977.83 sur macOS. Aucun changement applicatif n’a été réalisé pour ce handoff.

Les preuves natives et les benchmarks du nouveau comportement restent à produire pendant l’implémentation.
La préparation complexe faite ici porte sur l’architecture : sessions temporaires, portée des scans, dispatcher natif,
identités de ressources/instances et migration des boards. Ces éléments sont définis dans le plan, pas codés.

## Ce qu’il faut transmettre

1. Le dépôt au SHA indiqué ou un checkout plus récent dont Grok vérifiera les différences.
2. [Plan d’exécution ultra détaillé](../plans/2026-09-08-folder-viewer-plan.md).
3. [Matrice de validation et commandes](../plans/2026-09-08-folder-viewer-tests.md).
4. Ce message, avec `AGENTS.md` présent dans le dépôt.

Les documents sont autonomes : la conversation précédente et les artefacts ignorés par Git ne sont pas requis pour
comprendre le travail. Si Grok travaille sur un autre checkout, copier les documents nouveaux et les liens de roadmap
avec le code ; aucun commit/push automatique n’a été effectué dans cette préparation.

## Message à copier dans Grok

```text
Tu reprends le projet Infinite Viewer. Je veux que tu implémentes le recentrage produit décrit dans les deux
documents ci-dessous, en travaillant dans le dépôt existant, avec les outils locaux et en respectant AGENTS.md.

Lis d’abord :
- AGENTS.md
- docs/plans/2026-09-08-folder-viewer-plan.md
- docs/plans/2026-09-08-folder-viewer-tests.md
- docs/handoffs/grok-folder-viewer.md

Le code de référence du plan est 7622abb01bc7a949e00fb35f3f43e329cb1c2911. Vérifie le HEAD actuel et les changements
locaux ; préserve le travail déjà présent. Les noms d’API proposés dans le plan ne sont pas des fonctions existantes.
Ce plan est la nouvelle priorité produit. Les anciennes roadmaps gardent leurs preuves historiques et leurs budgets,
mais ne doivent pas te faire repartir d’abord sur un grand chantier Canvas avant d’obtenir la visionneuse demandée.

Le besoin principal : j’ouvre une photo depuis Finder/Explorer ou l’app ; elle apparaît immédiatement ; gauche/droite
parcourt seulement les autres images du même dossier, au même niveau de hiérarchie. La molette de souris zoome au
curseur sans Ctrl. Je choisis les dossiers : pas de scan global, pas de sous-dossiers implicites. Je veux ensuite une
grille spatiale à la Atlas for Mac et des moodboards indépendants contenant des images de plusieurs dossiers.

Commence par F0, puis réalise les lots F1 à F8 jusqu’au jalon H1 Photo. Ne te limite pas à reformuler le plan.
Travaille par tranches cohérentes, avec les régressions au plus bas niveau utile, puis les gates du dépôt. Les lots G
et B sont préparés en détail pour la suite ; ne les laisse pas retarder H1. À H1, présente la visionneuse utilisable,
les preuves et les limites, pour une vérification humaine du geste réel avant de faire des boards le chantier principal.

Respecte notamment ces décisions :
1. Le catalogue n’est pas un prérequis à l’ouverture d’une image ; une session temporaire résout les fichiers côté Rust.
2. La réconciliation d’un scan direct ne doit pas supprimer/marquer absents les descendants d’un ancien scan récursif.
3. Navigation, LOD, rendu, caméra et planification critique restent Rust. React affiche des snapshots sémantiques.
4. Retirer le polling JS de 350 ms du chemin de livraison des previews ; ne pas simplement réduire l’intervalle.
5. Un seul consommateur natif possède chaque résultat/lease du worker ; générations et fingerprints restent vérifiés.
6. Distinguer image demandée, prête et présentée. Une réponse tardive ne peut jamais remplacer une cible plus récente.
7. Le renderer actuel utilise des pages d’atlas 2048² et un budget de 2 uploads/8 MiB par frame : préparer un chemin
   haute résolution borné ; ne pas seulement changer les constantes 640/1280 en 4096.
8. Chaque occurrence d’une image dans un moodboard possède son propre nodeId ; une texture média peut être partagée.
9. Protéger les données existantes : migrations append-only, scopes explicites, origine des fichiers intacte,
   compatibilité des Canvas legacy et reliaison des sources manquantes.
10. Préserver les testids et les conventions Base UI, StyleX, TypeScript strict, Effect aux frontières et Zustand UI.

La baseline navigateur collectée lors de la préparation a 33 tests réussis dans les logs. Attention : le reporter
JUnit actuel écrit le même nom de fichier pour les deux specs ; le fichier final ne contient que quatre tests.
Conserve les preuves initiales et corrige ce défaut de collecte avec une régression avant de te fier au JUnit seul.
Ce défaut n’est pas une preuve d’échec des 33 tests, mais empêche d’utiliser ce XML comme rapport exhaustif.
Le lint initial échoue sur quatre erreurs déjà présentes dans tests/e2e/specs/desktop/smoke.e2e.ts : assertion unsafe
ligne 2549, égalité non stricte ligne 2993 et assertions inutiles lignes 3178–3179. Les traiter dans F0, en conservant
les vérifications et la sémantique null/undefined des tests. Ne pas désactiver les règles pour obtenir un succès.

Utilise Portly pour les jobs locaux sur cet hôte, Node 22 compatible, et les commandes du dépôt. Pas de nouveau
runner hébergé, de publication, de push ou de changement d’association système implicite. Les modifications locales
nécessaires sont autorisées ; ne redemande pas confirmation pour les choix courants déjà fixés par le plan.

Un E2E navigateur ne prouve ni le rendu natif ni la vitesse. Pour OS/WebView/IPC, produire des Tauri E2E locaux sur
chaque OS affecté ; pour cache/scheduler/viewport/rendu, produire des rapports optimisés avec percentiles, maximum,
samples, durée, SHA et machine. Si un hôte Windows ou un périphérique manque, continue les travaux indépendants et
déclare la porte restante. Ne prétends pas l’avoir validée et ne bloque pas le travail macOS utile pour cette seule raison.

Garde un journal : lot, fichiers, décision, tests, codes de sortie, rapports, limites et prochaine étape.
Ne rends pas un test vert en ajoutant des retries, en desserrant les budgets ou en masquant les erreurs.
Présente chaque résultat en distinguant conçu, implémenté, testé en navigateur, testé nativement et mesuré.

Si tu proposes de changer l’une des décisions d’identité, de portée, de lease ou de migration, documente l’alternative,
la raison et les preuves avant d’élargir les changements. Une revue ciblée peut être faite par Codex sur le diff et
un cas reproductible. Sans accès au code ou aux outils locaux, indique exactement ce qui manque ; n’invente pas de validation.
```

## État initial vérifié

| Élément                      | État lors de la préparation                                                                         |
| ---------------------------- | --------------------------------------------------------------------------------------------------- |
| Référence du code            | `7622abb01bc7a949e00fb35f3f43e329cb1c2911`                                                          |
| Modifications de cette passe | Documents de plan/transmission et liens de navigation documentaire uniquement                       |
| Serveurs et commandes        | Portly ; accès hors sandbox nécessaire sur cet hôte                                                 |
| E2E navigateur               | 29 tests shell + 4 tests thème, 2 specs réussies, sortie 0 ; aucune relance pour convertir un échec |
| Rapport XML                  | Incomplet : dernière spec seulement, 4 tests, 0 échec ; collision du nom de rapport à traiter       |
| Formatage et structure       | Six fichiers conformes à oxfmt ; liens locaux, tables et identifiants de tâches/cas vérifiés        |
| oxlint                       | Échec initial : 4 erreurs, 0 avertissement, dans le test desktop inchangé ; détails ci-dessous      |
| React Doctor 0.9.12          | Sortie JSON locale : code 0, 0 erreur, 25 avertissements sur 14 fichiers ; score désactivé          |
| Artefacts texte              | Sanitization et contrôle du dépôt réussis ; les binaires sont exclus de cette inspection texte      |
| Natif macOS/Windows          | Non rejoué dans cette passe documentaire ; aucun nouveau comportement applicatif livré              |
| Benchmarks optimisés         | Non exécutés dans cette passe ; aucune performance nouvelle revendiquée                             |
| Commit/push/message à Grok   | Aucun ; transmission manuelle par l’utilisateur                                                     |

### Échecs initiaux de lint à reprendre dans F0

Tous sont dans `tests/e2e/specs/desktop/smoke.e2e.ts`, inchangé pendant cette préparation :

- Ligne 2549 : `typescript/no-unsafe-type-assertion`. Lire la propriété une fois, vérifier son type puis l’utiliser.
- Ligne 2993 : `eslint/eqeqeq`. Préserver le sens « ni null ni undefined » par des comparaisons strictes explicites.
- Lignes 3178 et 3179 : `typescript/no-unnecessary-type-assertion`. Le garde précédent affine déjà les valeurs.

La commande de qualité séquentielle s’est arrêtée au lint : les commandes suivantes ont été lancées séparément.
La baseline n’est donc pas déclarée entièrement verte. La transmission documentaire reste possible ; un futur jalon
applicatif exigera la résolution de ces échecs et les validations adaptées aux changements.

React Doctor a analysé les 120 fichiers source de l’application, sans modification automatique. Ses 25 avertissements
doivent être évalués dans les lots concernés ; le code 0 correspond au seuil d’erreur du diagnostic. Le premier appel
interactif a été arrêté dans son menu, puis remplacé par cette collecte JSON terminée, sans modification du code.

## Ce qu’il faut demander à Grok au premier retour

- Résultat F0 : HEAD réel, état du travail local, outils et baseline, rapport de tests complet.
- Première tranche fonctionnelle F1/F2 : session de dossier et contrat de source temporaire avec régressions.
- Point de revue avant d’intégrer la portée des scans à la base réelle, puis avant de remplacer la consommation des leases.
- Aucun nouveau thème ou moodboard avancé comme substitut au parcours Photo.

Les vérifications documentaires portent sur six fichiers formatés, cinq liens locaux, quinze tables, quatre-vingts
identifiants de tâche et cent quatre cas de validation distincts. Les logs expurgés et le rapport React Doctor sont
conservés localement dans `artifacts/handoff-grok-2026-09-08/`. Ils ne sont pas requis pour comprendre ce plan et ne
remplacent pas les futurs gates sur les modifications de code de Grok.
