# Plan mouvement et canvas

Objectif : un visualiseur de références local-first capable de rivaliser avec Atlas for Mac sur le ressenti (Grid, Canvas,
plongée dans une image) tout en restant multi-OS. Ce plan corrige la première version produite le 28 novembre 2026.

## Corrections par rapport à la première version

- **NHS retiré.** Ce n’était pas une piste utile.
- **Les anciennes décisions de chrome ne bornent plus le plan.** [gpui-vs-react-chrome.md](gpui-vs-react-chrome.md)
  écartait GPUI avant la 0.1 ; ce plan le remplace sur ce point. Le shell natif GPU (GPUI ou `winit` + `wgpu` partagé)
  redevient une phase à part entière (M6), décidée sur mesures.
- **Le mouvement passe avant tout.** Le ressenti Atlas tient d’abord à la caméra et aux transitions, pas au toolkit du
  chrome. Tout ce qui suit vit dans les crates Rust (`viewport-engine`, `renderer-wgpu`), jamais dans React, et ne
  transite jamais par IPC à chaque frame.
- **Presse.** Cette app n’est accessible ni dans les sessions locales, ni dans les fils T3, ni dans Notion. Les
  constantes de ressort ci-dessous sont des valeurs par défaut sobres ; elles seront recalées sur Presse dès qu’un lien
  ou une capture sera disponible.

Diagnostic confirmé dans le code : seule l’inertie après glissement existe ; `fit_world_rect`, `center_on` et `reset`
téléportent ; le centre caméra est envoyé en `f32` au shader ; l’atlas n’a qu’un niveau de mip ; LOD fixes 160 / 640 ;
pas de coins arrondis ni d’ombre dans `synthetic.wgsl`.

## M1 — Caméra à ressort (livré dans ce changement)

- `viewport-engine/src/motion.rs` : ressort critique exact (indépendant du framerate, sans dépassement), zoom interpolé
  en log2, centre couplé au zoom pour qu’un point commun aux deux extrémités reste immobile à l’écran.
- `ViewportController::animate_to`, `animate_fit_world_rect`, `animate_center_on`, `animate_reset` ; toute
  manipulation directe (pointeur, molette, pincement) interrompt le vol là où il est ; re-cibler conserve la vitesse.
- Hôte : entrée en Focus, cadrage Compare, révélation d’un élément et réinitialisation voyagent au lieu de sauter. La
  boucle de frame existante (8,33 ms) est réveillée par les commandes qui démarrent un vol.
- `prefers-reduced-motion` est transmis une fois dans `ViewportSyncPayload.reducedMotion` : les mouvements
  programmatiques arrivent alors instantanément.

Reste à faire en M1 : re-synchroniser quand la préférence système change en cours de session, et rubber-banding aux
bornes de zoom.

## M2 — Rendu éditorial dans `renderer-wgpu`

Livré :

- Coins arrondis SDF anti-aliasés en pixels physiques, ombre portée douce analytique, anneau de sélection qui suit la
  forme. Rayon et flou se réduisent avec la taille de la tuile à l’écran : une grille dézoomée reste nette et les ombres
  ne débordent jamais sur la voisine. L’édition de recadrage garde des bords exacts.
- `SurfaceStyle::DARK` / `LIGHT` choisi par le thème ; l’élément actif est légèrement plus élevé.
- `cargo run -p infinite-viewer-renderer-wgpu --example surface_preview -- out.ppm [dark|light] [log2-zoom]` rend une
  scène hors écran pour inspecter le résultat sans lancer le shell.

Reste :

1. Chaîne de mips de l’atlas (génération GPU, marge de padding adaptée) et filtrage trilinéaire contre le scintillement.
2. Fondu de texture (couleur moyenne → 160 → 640 → pleine définition) ; nécessite un état d’animation par tuile côté
   renderer et le réveil de la boucle de frame. Couleur moyenne extraite au scan à la place de `color_seed`.
3. Élévation au survol (le renderer ne connaît pas encore le survol).
4. Rebasage caméra `f64` : faible priorité, les coordonnées actuelles restent sous ±1e5 où la précision `f32` suffit.
5. Benchmark GPU dédié : `bench:ci` ne mesure pas encore le coût fragment.

## M3 — Morphing de layout

Grid ↔ Canvas ↔ Focus ↔ Compare : chaque instance garde `source_rect` et `target_rect` et suit le même ressort que la
caméra, avec un léger décalage radial autour de l’élément actif. Les signets caméra par mode restent, mais la
transition d’entrée en Focus part de la caméra Grid courante pour donner l’effet de plongée dans l’image.

## M4 — Canvas à grande échelle

- Requête spatiale par rectangle monde dans le catalogue (R-Tree SQLite) au lieu de la fenêtre radiale de 1 024 items.
- Mises à jour incrémentales du buffer d’instances au lieu de reconstruire la scène à chaque glissement.
- Vue d’ensemble à 50 000+ éléments (blocs de couleur dominante), lasso, poignées de redimensionnement, guides
  d’alignement, cadres titrés, annuler / rétablir persistant.

## M5 — Médias et recherche

GIF / WebP / APNG animés et vidéo dans le worker média, palette OKLab au scan et recherche par couleur, glisser-déposer
OS dans les deux sens. Embeddings locaux optionnels (`ort` est déjà dans le workspace) pour la recherche visuelle.
Web clipper, import Eagle et serveur MCP restent des options, à reconsidérer après M4.

## M6 — Shell natif GPU

Laboratoire `apps/shell-lab` branché sur les crates existantes : GPUI avec la scène `renderer-wgpu` en texture partagée,
contre `winit` + `wgpu` avec un chrome GPU sur le même device. Critères : démarrage à froid, RAM, p99 de frame avec
chrome animé au-dessus du canvas, accessibilité (AccessKit). Le gagnant remplace le chrome React/Tauri ; les crates
Rust restent inchangées.
