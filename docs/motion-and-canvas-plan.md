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
- **Presse** ([site-demo-webgpu-novembre-2026](https://github.com/JLG-WOCFR-DEV/site-demo-webgpu-novembre-2026),
  section « Mouvement » de `PRESSE.md`) sert de référence de mouvement. Ce qu’on en reprend :
  - **le Gate** : une action fréquente ou déclenchée au clavier ne s’anime pas ;
  - **durées** : déplacement à l’écran 200–300 ms, entrée d’un élément ≈ 220 ms en opacité, survol 150 ms (levée de
    2 px et ombre), cascade 30–80 ms sur 8 éléments au plus, sortie plus courte que l’entrée, jamais d’ease-in ;
  - **mouvement réduit = réduire, pas supprimer** : garder l’opacité, retirer déplacements et échelles ;
  - à venir : un réglage « Douceur : aucune / subtile / expressive » dans la palette, un ralenti ×2–5 pour régler,
    et un lint de mouvement.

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
- Ressort à 18 rad/s : 95 % du trajet en ≈ 260 ms, dans la plage Presse.
- Gate clavier : le frontend retient la dernière modalité d’entrée (`input-modality.ts`) ; révéler ou réinitialiser
  depuis un raccourci ou la palette arrive sans vol (`instant`), depuis un clic le vol est conservé.

Reste à faire en M1 : re-synchroniser quand la préférence système change en cours de session, et rubber-banding aux
bornes de zoom.

## M2 — Rendu éditorial dans `renderer-wgpu`

Livré :

- Coins arrondis SDF anti-aliasés en pixels physiques, ombre portée douce analytique, anneau de sélection qui suit la
  forme. Rayon et flou se réduisent avec la taille de la tuile à l’écran : une grille dézoomée reste nette et les ombres
  ne débordent jamais sur la voisine. L’édition de recadrage garde des bords exacts.
- `SurfaceStyle::DARK` / `LIGHT` choisi par le thème ; l’élément actif est légèrement plus élevé.
- Fondu d’apparition : la première texture d’une image remplace son aplat en opacité à 14/s (95 % en ≈ 210 ms) ;
  un LOD plus net ne relance pas le fondu. Gardé sous mouvement réduit (opacité seule). La boucle de frame tourne tant
  qu’un fondu est en cours.
- Mipmaps de l’atlas : 4 niveaux générés sur le GPU après chaque envoi (moyenne 2×2 en lumière linéaire), filtrage
  trilinéaire. Chaque aperçu occupe un bloc aligné sur 8 texels dont la marge de 8 px répète ses pixels de bord : aucun
  niveau ne mélange deux images voisines. Coût : environ 19 % de miniatures en moins par page d’atlas.
- Élévation au survol (souris seulement) : levée de 2 px, ombre plus basse et plus dense, montée à 20/s (≈ 150 ms),
  descente à 30/s (sortie plus courte). Animée sur le GPU à partir d’instants dans l’uniforme ; un survol qui ne change
  pas de tuile ne redessine rien. Mouvement réduit : l’ombre seule. Événements `pointerHover` / `pointerLeave` envoyés
  par le frontend (macOS) et par l’overlay natif Linux ; l’overlay Windows reste à brancher (non compilable ici).
- `cargo run -p infinite-viewer-renderer-wgpu --example surface_preview -- out.ppm [dark|light] [log2-zoom] [ms]` rend
  une scène hors écran, `ms` après l’arrivée des textures, pour inspecter le résultat sans lancer le shell.

Reste :

1. Couleur moyenne extraite au scan à la place de `color_seed`, pour que le fondu parte d’un aplat juste ; fondu
   enchaîné entre deux LOD.
2. Rebasage caméra `f64` : faible priorité, les coordonnées actuelles restent sous ±1e5 où la précision `f32` suffit.
3. Benchmark GPU dédié : `bench:ci` ne mesure pas encore le coût fragment.

## M3 — Morphing de layout

Grid ↔ Canvas ↔ Focus ↔ Compare : chaque instance garde `source_rect` et `target_rect` et suit le même ressort que la
caméra, avec une cascade radiale autour de l’élément actif (30–80 ms entre anneaux, 8 au plus, jamais bloquante). Les signets caméra par mode restent, mais la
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
