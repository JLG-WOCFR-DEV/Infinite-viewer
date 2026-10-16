# Infinite Viewer — profils d’entrée et roadmap Astra → Grok

19 septembre 2026. Base auditée : 0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f, avec modifications locales.
Référence : [audit du viewer](../audit-viewer-2026-09-19.md).
Point d’entrée exécutable : [passation Cursor/Grok](../cursor-grok-handoff.md).

**Dernière décision de Jérôme : passation anticipée à Grok ; ChatGPT se limite aux points difficiles.**
V1, le cœur de V2 et le correctif dispatcher V4 sont déjà dans le checkout. Ne pas recommencer ces lots.
La [passation détaillée](../cursor-grok-handoff.md) pilote la reprise et précise les preuves, limites et
lots G1–G6 restants. Suivi historique : [journal d’implémentation](../viewer-polish-execution.md).

**Décision de Jérôme attendue : profil 1, 2 ou 3. Aucun profil n’est encore adopté ni implémenté.**
Ce sont trois alternatives pour choisir un comportement par défaut cohérent, sans construire trois
interfaces. Cette roadmap remplace les choix d’entrée provisoires de l’audit.

## Trois profils, un clavier commun

Il n’existe pas de norme universelle pour la molette d’un viewer. Ces profils assemblent des usages
reconnaissables ; ils ne reproduisent pas intégralement Atlas, Aperçu ou Eagle.
Le profil concerne la **molette de souris en Photo**. Le trackpad, les panneaux et la Grille gardent
des règles communes. « Commande » signifie ⌘ sur Mac, Ctrl sous Windows.

| Geste en Photo              | 1 — Photo, recommandé                | 2 — Atelier                                 | 3 — Tri rapide                           |
| --------------------------- | ------------------------------------ | ------------------------------------------- | ---------------------------------------- |
| Molette verticale de souris | Zoom ancré sous le pointeur          | Déplacer verticalement l’image agrandie     | Image précédente/suivante                |
| Commande + molette          | Zoom ancré sous le pointeur          | Zoom ancré sous le pointeur                 | Zoom ancré sous le pointeur              |
| Déplacer l’image agrandie   | Glisser ; deux doigts au trackpad    | Glisser ; molette ; deux doigts au trackpad | Glisser ; deux doigts au trackpad        |
| Parcourir les images        | ← / →                                | ← / →                                       | ← / → ou molette                         |
| Pincer au trackpad          | Zoom au centre du geste              | Identique                                   | Identique                                |
| Usage privilégié            | Consultation et inspection du détail | Travail dans une grande image               | Sélection rapide de nombreuses photos    |
| Compromis                   | La molette ne parcourt pas la série  | Le zoom souris demande une touche           | Un coup de molette peut changer de photo |

Dans le profil 2, une image entièrement ajustée reste stable si elle n’a rien à faire défiler.
Dans le profil 3, défiler vers le bas avance, vers le haut recule, sans bouclage. Les crans accumulés
ne doivent pas créer une file de centaines de changements ; répondre immédiatement à l’inversion.
Le défilement horizontal reste un déplacement, jamais une navigation de série.

**Trackpad, les trois profils :** deux doigts déplacent l’image agrandie ; le pincement zoome.
Une inertie ne change pas d’image et ne devient pas un zoom lorsqu’une touche est pressée en cours
de geste. Magic Mouse et souris à roue libre doivent être qualifiées : leur identité ne se déduit
pas de la seule amplitude d’un delta. Prévoir une correction Auto/Souris/Trackpad en réglage avancé.

**Grille et panneaux :** défilement normal. Le zoom explicite en Grille règle la taille des vignettes
avec une ancre par identité ; il ne déclenche pas le zoom Photo.
**Canvas :** déplacement du plan et zoom explicite distincts de la manipulation des images.
Conserver Espace pour l’aperçu existant ; Espace+glisser n’est pas ajouté dans cette tranche.

| Action commune                   | Contrat clavier/souris                                                          |
| -------------------------------- | ------------------------------------------------------------------------------- |
| Ouvrir / ajouter un dossier      | ⌘O / Ctrl+O ; ⌘⇧O / Ctrl+Shift+O pour l’ajout distinct                          |
| Recherche / commandes            | ⌘F / Ctrl+F ; ⌘K / Ctrl+K                                                       |
| Préférences                      | ⌘, sur Mac ; Ctrl+, sous Windows, affiché dans le menu                          |
| Photo depuis la Grille           | Entrée ou double-clic ; Espace conserve l’aperçu réversible existant            |
| Précédente / suivante            | ← / → en Photo ; navigation spatiale existante en Grille                        |
| Ajuster / 100 %                  | ⌘0 / Ctrl+0 ; ⌘1 / Ctrl+1 ; Z bascule                                           |
| Zoom                             | + / − dans le viewport ; alias ⌘+ / ⌘− ou Ctrl+ / Ctrl− ; pavé numérique inclus |
| Informations / favori / rotation | I ; F ; R / Maj+R, hors saisie et contexte modal                                |
| Plein écran                      | ⌃⌘F sur Mac ; F11 sous Windows                                                  |
| Annuler / rétablir               | ⌘Z / Ctrl+Z ; ⌘⇧Z / Ctrl+Shift+Z, selon le contexte                             |
| Fermer / revenir / aide          | Échap selon la couche active ; ? ouvre l’aide                                   |

Ajuster/100 % conserve les raccourcis du produit, sans revendiquer une équivalence avec Aperçu.
Les notes/couleurs existantes restent accessibles ; l’aide décrit chaque touche. Le double-clic
en Photo n’est pas modifié dans cette tranche. Les saisies gardent leurs raccourcis et leur pile
d’annulation. Les commandes système fermer/minimiser/quitter restent prioritaires.
Les personnalisations valides sont conservées.

## Répartition IA et effort

**Astra tranche les ambiguïtés ; Grok implémente les lots bornés et leurs preuves.**
Plan initial : passation par V1, puis V2 et le polish indépendant de V5, sans attendre le choix de molette.
À la reprise actuelle, V1 est déjà fait : utiliser l’ordre G1–G6 du handoff, pas recommencer ce plan initial.
Il n’y a pas de revue Astra obligatoire après chaque petit correctif.

Taille relative : **S** = correctif ciblé ; **M** = plusieurs composants, par incréments ;
**L** = plusieurs couches ou qualification native, à découper. Ce ne sont pas des durées de génération.
Les niveaux high/xhigh sont conseillés pour Astra. Pour Grok, « modéré/élevé » est une consigne de
profondeur de travail, sans supposer un paramètre disponible dans Cursor.

| Lot                                        | IA / effort                                | Taille | Dépendance                  | Critère de sortie                                                                                       |
| ------------------------------------------ | ------------------------------------------ | ------ | --------------------------- | ------------------------------------------------------------------------------------------------------- |
| A0 — cadrage                               | Astra high                                 | S      | Audit                       | **Livré ici** : profils, contrat clavier et invariants. Choix du profil ouvert.                         |
| V1 — base fiable                           | Grok, modéré                               | S      | A0                          | Types corrigés, runner E2E fiable, validation documentée.                                               |
| V2 — clavier et découverte                 | Grok, élevé                                | M      | V1, contrat A0              | Dispositions et réservations correctes ; registre commun à exécution, menus, aide, palette et réglages. |
| A1 — contrat des gestes natifs             | Astra xhigh                                | M      | Choix du profil             | Phases, adaptation des plateformes et vecteurs de conformité ; handoff dès ces décisions rendues.       |
| V3 — gestes cohérents                      | Grok, élevé                                | L      | A1, V2                      | Profil choisi, préférence de périphérique, recette physique et native par OS.                           |
| V4a — mesurer et corriger les petits coûts | Grok, élevé                                | M      | V1                          | Baseline des étapes, sélection 50k et idle ; correctifs bornés avec rapports avant/après.               |
| A2 — arbitrage moteur si nécessaire        | Astra xhigh                                | M/L    | Mesures V4a                 | Cause isolée et contrat scheduler/cache/détail, seulement si les mesures l’exigent.                     |
| V4b — optimiser sur preuve                 | Grok, élevé                                | M/L    | A2 si architecture modifiée | Budgets release conservés ; priorité de l’actif et annulation prouvées.                                 |
| V5 — consultation aboutie                  | Grok, modéré à élevé                       | M      | V1 ; V2 pour l’aide         | Vocabulaire, focus, mouvement réduit, rail honnête, qualité disponible explicite.                       |
| V6 — qualification locale                  | Grok, élevé ; Astra sur anomalie difficile | L      | V2–V5                       | Parcours natif et packaging vérifiés, preuves au même état de source pour les OS affectés.              |

V4a et le polish indépendant peuvent avancer quand V3 attend le choix ou du matériel.
Un seul lot de code à la fois dans ce checkout ; ce tableau n’autorise pas des modifications concurrentes.
Chaque passage Astra produit une décision, les interfaces affectées, les cas de test et le prochain
lot Grok. Ne pas transformer A1/A2 en refonte générale.

## A0 — contrat transmis maintenant

### Clavier

1. Étendre le registre existant : identité d’action stable, contextes, disponibilité, bindings par
   plateforme, libellés et répétition. Ses consommateurs partagent cette définition.
2. Normaliser lettres et ponctuations avec event.key. Réserver event.code aux actions explicitement
   physiques, notamment la ligne de classement si ce choix est conservé. Tester cette exception
   séparément des lettres AZERTY. Même normalisation pour F11 et sa réservation.
3. Conserver Meta, Control, Alt/Option et Shift séparément. Résoudre primary par plateforme,
   pas par metaKey || ctrlKey. AltGr, composition, touches mortes et événements déjà consommés
   ne déclenchent pas d’action. Tester + et les modificateurs sur chaque disposition/pavé numérique.
4. Propriété des entrées : saisie/IME et composants modaux d’abord ; outil actif ensuite ; vue puis
   application. Conserver les gardes existantes. Les conflits couvrent aussi Canvas. Une action
   désactivée ne doit pas tomber sur une autre commande de même raccourci.
5. Réserver les commandes OS avec une raison compréhensible, notamment ⌘Q/⌘M/⌘W et les équivalents
   Windows. Une ancienne affectation devenue invalide doit être expliquée et réparable.
6. Versionner et tester la migration. Conserver les personnalisations valides ; ne pas réinitialiser
   tous les réglages. Aide, menus et exécution affichent/emploient le même binding réel.

### Gestes

- Séparer profil de comportement et périphérique. Une préférence Auto/Souris/Trackpad corrige la
  détection ; ne pas créer une préférence différente pour chaque adaptateur.
- Normaliser unités/modificateurs/coordonnées à la frontière plateforme. Caméra, bornes, ancrage
  et animation restent en Rust. Aucun état caméra par frame dans Tauri IPC.
- Une intention reste stable jusqu’à la fin du geste et de son inertie. Dédupliquer pinch WebKit
  et wheel lorsqu’ils représentent le même geste. Une inversion répond immédiatement.
- Le panneau sous le pointeur possède son défilement. Un drag terminé n’ouvre pas une image
  par clic résiduel. Une modale interdit les gestes sur le viewport derrière elle.
- A1 choisit le partage du code ou des vecteurs normatifs entre WebView et Windows. Ne pas prétendre
  disposer d’une identité matérielle ou de phases d’inertie absentes de l’API.

**Livrable borné A1 :** table événement → intention, états début/actif/inertie/fin/annulation,
fallback sans phases natives, unités/sens/ancre, déduplication, cadence du profil 3 s’il est choisi,
schéma de préférence et tests de conformité. Grok doit pouvoir implémenter sans inventer une
convention par plateforme.

## Fiches d’exécution Grok

### V1 — commencer immédiatement

- Corriger les types Node manquants de packages/ui/src/contrast.test.ts, dans le périmètre de test
  de packages/ui/tsconfig.json ou une configuration dédiée. Ne pas étendre les API runtime UI.
- Durcir tests/e2e/scripts/run-browser-e2e.mjs et browser-e2e-support.mjs : port explicite occupé
  = échec clair ; allocation automatique = port réellement lié transmis au runner ; HTTP 200
  d’un autre projet = jamais une preuve de disponibilité. Ne pas arrêter le projet voisin.
- Régression avec serveur étranger et serveur possédé qui échoue avant readiness. Vérifier nettoyage
  des processus et cohérence du port WebdriverIO.
- Réconcilier les états documentaires utiles avec les nouvelles preuves. Conserver le rouge initial
  sur 1420 et les limites natives.
- Sortie : typecheck intégral, régressions, format/lint, E2E navigateur et React Doctor exécutés.
  Trier les avertissements ; aucun objectif artificiel de score Doctor à 100.

### V2 — deux incréments

1. Normalisation, réservations et migration dans shortcut-bindings.ts, keyboard-shortcuts.ts et
   leurs tests ; intégration dans use-application-shortcuts.ts en conservant les gardes.
2. Consommateurs du registre et commandes ouvrir/rechercher ; menus natifs dans le shell Tauri.
   Compléter l’aide et afficher les bindings personnalisés.

Régressions : key=z/code=KeyW ; key=,/code=KeyM avec ⌘ ; F11 ; refus ⌘Q/⌘M ; Ctrl distinct de Meta ;
AZERTY/QWERTY/pavé numérique ; AltGr/IME ; touches maintenues ; conflits Canvas ; personnalisation
conservée ; saisie et retour du focus. Browser E2E puis natif local sur les OS affectés.

### V3 / V4 — séparer gestes et scheduler

V3 concerne notamment use-viewport-input.ts et windows_viewport_overlay.rs. Implémenter A1,
ses tests et la recette souris crantée/libre, trackpad Mac/Windows, pinch, inertie, limites, panneaux,
drag et reprise du focus. Le choix utilisateur est requis avant de modifier le défaut de molette.

V4 trace entrée → demande → cache/décodage → upload → première présentation → détail disponible.
Mesurer idle avec bibliothèque non vide, fenêtre masquée, rafale/inversion et sélection 50k.
Les changements de structures de sélection préservent l’ordre. Réévaluer les polls 250/350/120 ms
sur preuve ; ne pas additionner leurs périodes pour inventer une latence. Ne pas remplacer tous les
await par Promise.all. Une modification d’ownership, priorité ou annulation passe par A2.

### V5 / V6 — résultat visible et qualification

Conserver Quiet Gallery, clarifier Photo/Grille, compléter l’aide, appliquer le token de focus
et respecter le mouvement réduit. Le rail actuel affiche des noms : le nommer « Images voisines ».
De vraies miniatures forment un incrément séparé avec budget mémoire et pipeline autorisé.
Prévoir un seul point d’entrée clavier au rail et une navigation interne.

Montrer discrètement la limite de qualité à 100 %. Un JPEG embarqué RAW n’est pas un développement
complet. Préserver le travail couleur local en cours ; ne pas le certifier sans recette native.

V6 couvre ouvrir → voir net → zoomer → parcourir → retrouver son contexte, clair/sombre,
1024 × 700, texte 130 %, clavier seul, VoiceOver/NVDA et perte du worker. Pour Metal, preuve par surface
native/capture OS : un PNG WebView noir ne valide pas l’image. Packaging, installation, ouverture
depuis le système et reprise après fermeture restent des validations locales.
Windows non exécuté reste explicitement non qualifié.

## Preuves et retour vers Astra

Portly pour commandes bornées/serveurs ; qualité locale uniquement. Chaque bug : régression au plus bas
niveau utile, rouge, correction, vert, E2E avant passation. Natif local sur chaque OS affecté pour
fenêtres/WebView/IPC/plateforme. Les data-testid restent stables.

Viewport/cache/scheduler/rendu : JSON **release** avant/après avec p50, p95, p99, maximum, effectif,
durée, SHA, machine, état du checkout et scénario. Respecter [les budgets](../performance-budgets.md),
dont CPU frame p95 ≤ 8,33 ms et p99 ≤ 12 ms. Une mesure CPU ne prouve pas entrée→photon.
Aucun budget assoupli implicitement. Rapports expurgés sous artifacts/validation/viewer-polish/lot ;
aucun média source privé.

Retour vers Astra si contrat ambigu, ownership caméra/IPC remis en jeu, divergence native malgré
le contrat ou budget régressé sans cause isolée. Fournir **reproduction, attendu/observé, diff ciblé,
rapport brut, décision nécessaire**. Texte/style, câblage et corrections ordinaires restent chez Grok.

Tuilage source >4096, développement RAW et comparaison synchronisée restent des chantiers ultérieurs.
Pas de commit/push/publication automatique. Une preuve de livraison exige un SHA propre ;
les diagnostics du working tree sale restent identifiés comme tels.
