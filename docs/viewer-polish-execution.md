# Infinite Viewer — journal d’implémentation du 19 septembre 2026

Chantier de la [roadmap](plans/2026-09-19-viewer-polish-ai-roadmap.md). **Dernière décision de Jérôme :
passation anticipée à Grok, ChatGPT réservé aux points difficiles.** Le document d’exécution courant
est la [passation détaillée](cursor-grok-handoff.md) ; ce journal conserve les incréments et leurs preuves.
Le profil souris 1/2/3 attend encore la décision de Jérôme ; cela ne bloque pas V1/V2 et le polish.

## V1 — base fiable, implémenté et vérifié

- Types UI runtime séparés des types de tests ; Node déclaré explicitement pour ces derniers.
  Le typecheck exécute les deux configurations. Régression initiale reproduite, puis intégralité verte.
- Le runner navigateur possède directement son serveur Vite et attend son écoute réelle. Port
  éphémère automatique par défaut ; port explicite strict. Le port effectivement lié est transmis
  à WebdriverIO. Un HTTP 200 d’un autre projet ne peut plus servir de readiness.
- Régressions : serveur étranger conservé, aucun repli vers un autre port explicite, démarrage
  échoué nettoyé, absence de socket refusée, écoute propre et fermeture sur port automatique.
- En cas d’échec du démarrage ChromeDriver, le serveur déjà ouvert est également fermé.

Preuves sous artifacts/validation/viewer-polish/v1/ : typecheck-before.log rouge, typecheck-after.log
vert, runner-tests.log (39 tests), lint.log et format.log verts, unit.log, browser.log (49/49,
code de sortie 0). Le premier lint des nouveaux tests a échoué ; lint-first.log le conserve.
React Doctor : score 81, 0 erreur, 14 avertissements dans le scope changed par rapport à origin/main.
Ce scope couvre des changements antérieurs à V1 ; il n’est pas comparable au compte full de 19
de l’audit. Aucun composant React applicatif n’a été modifié dans V1.

Les E2E natifs et benchmarks moteur ne sont pas rejoués pour V1, qui ne modifie pas le runtime
natif, le viewport ou le scheduler. Les limites natives de l’audit restent ouvertes.

## V2 — premier incrément clavier, limite du pilote natif reproduite

La normalisation suit les lettres et ponctuations de la disposition, tout en conservant explicitement
la ligne physique des chiffres pour le classement. Control et Command sont distincts ; Meta n’est
plus Ctrl sous Windows. Touches mortes et AltGr restent à la saisie. La réservation F11 emploie
la même casse que l’exécution ; les commandes OS et les conflits Canvas sont protégés.
Un ancien binding système invalide n’est pas exécuté, même s’il est déjà enregistré.

Les cinq régressions initiales sont conservées dans v2/shortcut-before.log. Après correction :
44 tests ciblés verts, ensemble des tests npm vert, E2E navigateur **51/51**, lint/types/format verts.
React Doctor reste à 81, 0 erreur, 14 avertissements dans le même scope changed que V1.
Les tests E2E utilisent désormais le modificateur principal de l’OS pour les commandes communes ;
la personnalisation explicite Control+R conserve son test indépendant.

Preuves : artifacts/validation/viewer-polish/v2/. Reconstruction native réussie (tmp_6ddc6a16).
Suite clavier macOS : **5 passent, 1 échoue** (tmp_faa194d8, native-keyboard.log).
L’échec est le double-clic après les vérifications clavier Ajuster/100 %, qui passent elles-mêmes.
Le scénario isolé échoue aussi (tmp_128c4641, native-photo-isolated.log). Une trace ciblée
(tmp_746d3248, native-photo-trace.log) montre deux séquences mousedown/mouseup/click, detail=0,
sans événement dblclick ni transition d’inspection. L’implémentation actions.rs du pilote embarqué
tauri-plugin-wdio-webdriver 1.4.0 synthétise Click sur PointerUp mais ne synthétise pas DoubleClick.
Ce résultat ne prouve pas une panne du vrai geste système dans le viewer. Il interdit de déclarer
la suite native entièrement verte. Le prochain diagnostic doit corriger/qualifier le transport
du double-clic et vérifier un vrai geste système, sans remplacer silencieusement le test par un mock.
L’instrumentation temporaire a été retirée ; ses traces et les rouges sont conservés.
Ce premier incrément est suivi par le registre décrit ci-dessous. V2 n’est pas encore clos.

## V2 — registre, recherche et réparation des préférences

Le nouveau shortcut-registry.ts centralise identités, libellés, contextes, règles de répétition,
bindings par plateforme et alias. Exécution, réservations, aide, palette et préférences le consomment.
Les menus natifs restent à raccorder ; le registre ne prétend pas encore couvrir leur cycle de vie.

- Ouvrir : Commande+O ; ajouter un dossier : Commande+Maj+O.
- Commande+F ouvre une recherche d’images dédiée ; Commande+K garde la palette de commandes.
  La recherche possède son libellé accessible et reçoit le focus. Fermer puis rouvrir la palette
  rétablit les commandes. Les dialogues actifs restent propriétaires de leurs entrées.
- Favoris et rotations ignorent la répétition d’une touche maintenue. Zoom et navigation restent
  répétables. Les alias Commande+/Commande− restent utilisables après personnalisation de +/−.
- L’aide inclut favoris, deux rotations, ouverture, recherche, notes et couleurs. Les métadonnées
  des commandes d’ouverture affichent les raccourcis de la plateforme.
- Le stockage porte shortcutBindingsVersion=2. La normalisation des anciennes combinaisons est
  idempotente ; un champ mal formé revient seul à sa valeur par défaut. Une personnalisation en
  conflit reste visible, désactivée et expliquée. Réparer une touche conserve les autres choix.

Preuves sous artifacts/validation/viewer-polish/v2-registry/. Les régressions initiales (aide incomplète,
métadonnées d’ouverture absentes, perte d’une personnalisation sans rapport) sont dans before.log.
Types intégraux, lint et format verts ; npm test : 392 desktop + 46 contrats + 7 UI + 39 infrastructure
E2E, tous verts. React Doctor : 81, aucune erreur, 17 avertissements dans le même scope changed que V1.
Les trois nouveaux avertissements concernent des parcours de petites listes du registre/formatage
des raccourcis, pas les collections d’images ; aucun gain moteur n’est revendiqué par ce lot.

Le premier parcours navigateur a une attente erronée : « Ouvrir une image » n’est pas une suggestion
initiale quand une bibliothèque est ouverte. browser.log garde ce rouge. Le test corrigé saisit le
nom de la commande ; aucun comportement produit n’a été modifié pour satisfaire cette attente.
Un autre scénario vérifie conflit expliqué → réparation locale → version persistée → rechargement.
E2E navigateur final **53/53** (tmp_ffdc9e9b, browser-final.log), dont la réparation persistée.
Reconstruction native réussie (tmp_a75bfb24). E2E clavier macOS **6 passent, 1 échoue**
(tmp_8ee98a07, native-keyboard.log) : recherche et restauration de la palette passent ; même échec
au premier double-clic du pilote, après validation des raccourcis Ajuster/100 %. Ce résultat ne
remplace pas la qualification d’un double-clic système réel.

Vérification native distincte via Computer Use, sur le bundle de test reconstruit, le 19 septembre
à 13:28 UTC : ouverture des exemples, Photo, puis deux doubles-clics système sur le viewport.
L’arbre d’accessibilité et les captures de fenêtre montrent **Ajuster activé → 100 % activé → Ajuster
activé**, avec entrée puis sortie du chrome immersif. Le geste réel passe ; le test WebDriver reste
rouge. Les captures montrent un aplat, pas une image décodée. Le journal confirme « GPU aucune
texture », LOD 160/512 en file et « viewport scene was superseded by a newer request ».
Cela valide la transition d’inspection uniquement, pas la qualité d’image ni la première présentation.
Le pipeline d’aperçus de V4 reste prioritaire. L’ouverture native a également exposé un libellé de
diagnostic encore codé en dur « Ctrl+Alt+J » sur Mac : consommateur restant du registre pour V2.
Résumé de cette observation distincte : native-system-gesture.json, à côté des logs du lot.

Prochaine tranche V2 : menus natifs et leur disponibilité, en conservant les opérations d’édition
des champs et une seule exécution par commande ; terminer les libellés du diagnostic. Le pilote
et le geste système sont deux transports distincts ; corriger le premier conserve le rouge initial.

## V4 — première présentation, panne native reproduite

Le test preview-presentation.e2e.ts ouvre les exemples par le bouton utilisateur puis Photo, sans
soumettre directement un job ni hydrater artificiellement une texture. Il exige une largeur et
une hauteur résidentes pour l’image active. Avant correction : échec après 20 secondes,
residentWidth/Height=null, texturedAssets=0, aucun upload en attente, worker prêt, aucun job actif.
Le rapport natif indique quatre candidats, mais aucun résultat observé. Preuve :
artifacts/validation/viewer-polish/v4-preview/native-before.log (tmp_f74b445a).

La lecture du point de démarrage révèle une inversion : claim_dispatch_loop retourne l’ancienne
valeur du booléen, donc false au premier appel ; ensure_media_dispatch_loop retourne alors avant
de créer le dispatcher. Les décodages ne peuvent pas atteindre la collecte des événements et
l’ingestion native. Deux tests ciblent le premier appel et 16 appels concurrents : tous deux rouges
avant correction, puis verts avec l’inversion du résultat atomique. Un seul appel possède désormais
le dispatcher, sans changement du protocole ni transfert de pixels par les commandes Tauri.

Le test Photo qualité existant exige maintenant lui aussi une image résidente. Une frame valide
ou un état worker ready ne suffisent plus pour passer ce contrôle.

Après reconstruction native, le scénario ciblé passe : trois textures résidentes et un premier
aperçu 160×120 pour l’actif. Le scénario renforcé vérifie ensuite le détail complet 512×384
(tmp_b60b50d5, native-detail.log et full-detail-after.json). Le parcours Photo plus large reste rouge
sur la fermeture du menu après le clic de thème (native-after.log). Son contrôle initial d’image et
la navigation passent ; cet échec ultérieur reste ouvert, sans remplacement par un mock.

**La résidence GPU ne valide pas la présentation visuelle.** La recette Computer Use du bundle
reconstruit, avec exemples intégrés, montre une surface blanche en Grille et en Photo, tandis que
le diagnostic annonce GPU 512×384, LOD 512 et cinq décodages terminés sans échec. Le transfert est
réparé ; la composition/presentation native reste à diagnostiquer avant de déclarer l’image visible.
La capture de fenêtre et l’arbre d’accessibilité sont dans la trace de conversation ; les faits sont
résumés dans native-visual-observation.json. Aucun contrôle ICC, Retina ou Windows n’est revendiqué.

Les deux lancements manuels Portly ont échoué sur le contrat de profil de test (dossier absent,
puis nom/emplacement non conformes). Computer Use a ensuite ouvert le bundle par son chemin :
la recette visuelle ne bénéficie donc pas d’une isolation de profil vérifiée. Le bundle observé a
été fermé par le nettoyage ciblé. Cette limite de préparation doit être levée pour la prochaine
recette ; elle est distincte du scénario exécuté avec succès par le runner natif.

Types, lint, format et navigateur **53/53** passent. React Doctor reste à 81, aucune erreur et
17 avertissements. Les tests Rust par défaut passent (**103 verts, 1 ignoré préexistant**, sidecar
Magika requis pour ce dernier). Clippy all-targets/all-features passe sans avertissement.
La suite Rust all-features finale passe aussi : **104 verts, 1 ignoré préexistant**
(tmp_6a826cf4, rust-tests-compiled.log). Le lot compilation/Clippy/tests précédent a atteint sa
limite de 15 minutes au démarrage des tests : ce timeout reste enregistré, puis les tests compilés
ont été exécutés dans un job distinct. Aucun échec de test n’a été transformé en succès par retry.

La baseline before-release.json est optimisée, avec SHA/machine, p50/p95/p99/max, effectifs et durée.
Les six scénarios moteur passent les budgets avant et après (after-release.json), sans modification
des seuils. Ces rapports mesurent les primitives du moteur,
pas le délai entrée→photon ni le démarrage du dispatcher Tauri. Le checkout sale rend ces mesures
diagnostiques : elles ne constituent pas une preuve de livraison à SHA propre.

## Suite

### V4 — contre-vérification native avec profil isolé

Le 19 septembre vers 14:02 UTC, le même bundle corrigé est lancé par Portly (tmp_c7895697) avec
un dossier créé par mktemp sous TMPDIR, préfixé infinite-viewer-e2e-profile-, et le worker explicite.
Le processus est vérifié actif avant l’attachement Computer Use. Cette fois, les captures de fenêtre
montrent les images : horizon puis portrait en Photo sombre, portrait en clair, et les trois exemples
en Grille claire. Le menu s’ouvre et se ferme par clic système, avec retour du focus au déclencheur.
Deux doubles-clics réels basculent Ajuster → 100 % immersif → Ajuster avec restauration du chrome.

La surface blanche antérieure **n’est pas reproduite dans ce lancement isolé**. Sa cause n’est pas
établie ; aucune modification du moteur n’est justifiée par cette seule observation. Ce contrôle
visuel est distinct des sondes de résidence GPU et des échecs WebDriver qui restent consignés.
Preuve structurée : artifacts/validation/viewer-polish/v4-native-composition/native-system-check.json ;
captures dans la trace de conversation. Cela ne qualifie ni ICC, ni Retina, ni Windows, ni packaging.

Recette de lancement à conserver : créer le profil avant lancement dans le répertoire temporaire
système avec le préfixe exigé ; utiliser un chemin absolu vers le bundle pour permettre le nettoyage
E2E ciblé. Ici, le lancement relatif a été arrêté directement avec Portly après la recette.

Le parcours Photo isolé passe ensuite (tmp_ebbd6518, menu-probe.log). La séquence aperçu puis Photo
(tmp_048d3d41) reste **rouge, 0/2 specs**, code 1 : aperçu sans détail dans le log agrégé, puis Photo
sur inspector-name non affiché, avant le menu. Le JUnit aperçu sur disque est ancien et ne représente
pas ce dernier run ; la collecte des échecs de session est à fiabiliser. Aucun bug de menu n’est déclaré
corrigé par le passage isolé. La sonde temporaire DEBUG-menu-transport a été retirée.

**Passation anticipée demandée par Jérôme :** arrêter ici l’implémentation générale et reprendre via
docs/cursor-grok-handoff.md, avec six lots détaillés, contrats, fichiers, commandes et limites.
Les diagnostics difficiles établis sont transmis ; l’application complète n’est pas déclarée terminée.
Contrôle final de passation tmp_56d82f1f : types, lint, format et navigateur **53/53** verts, code 0.
Journaux handoff-* sous v4-native-composition/. Les rouges natifs restent ouverts pour Grok.

V2 : terminer les menus natifs et leur qualification. A1/V3 attendent le choix de profil pour changer la molette.
V4–V6 restent à réaliser et à qualifier. Le but global n’est pas terminé.

Base Git auditée : 0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f. Working tree non commité.
Les modifications couleur préexistantes dans crates/media-worker sont conservées.

## G1 — libellés diagnostic via le registre, implémenté et vérifié

Le journal, le message de démarrage, l’aide, la palette et l’intro des préférences consomment
`fixedShortcutDisplayLabel` : binding réel du registre + formateur existant. Mac `⌥⌘J`, Windows
`Ctrl+Alt+J`. Les boutons Ajuster/100 % utilisent `fit`/`actual`. Pas de second tableau, pas de
caméra. Le raccourci diagnostic est fixe : une personnalisation d’une autre touche ne le change pas.

Preuves `artifacts/validation/viewer-polish/g1/` : typecheck, lint, format et diff-check verts ;
npm test 396+46+7+39 ; E2E navigateur **54/54** (tmp_9252851d, browser.log) dont le hint du journal,
le log de prêt et la palette/préférences. React Doctor inchangé : 81, 0 erreur, 17 avertissements.
Ce lot ne clôt pas V2 : menus natifs et double-clic WebDriver restent ouverts. Prochain lot : G2.

## G2 — menus natifs et dispatch commun, implémenté et vérifié

Le shell installe un menu Tauri réel (`native_menu.rs`). Fichier/Affichage/Image dispatchent vers le
même handler que le clavier, avec exclusion 80 ms sauf zoom/précédente/suivante (répétables).
Édition reste aux items prédéfinis. ⌘Z dans une note n’annule pas la corbeille ni une rotation.
La disponibilité suit sélection/modale/layout, pas la caméra. Les accélérateurs suivent le registre.

Preuves `artifacts/validation/viewer-polish/g2/` : quality tmp_019876f4 ; Clippy tmp_164986af ;
navigateur **55/55** (tmp_486a1234) dont ⌘Z dans la note ; natif macOS tmp_70cf64f4 menu **2/2**,
clavier **7/8** — l’échec restant est le double-clic WebDriver déjà documenté. Windows non testé.
Prochain lot : G3.
