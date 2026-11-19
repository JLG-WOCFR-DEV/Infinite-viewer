# Pistes tirées de gpui-kit, Native Shell et vercel-labs/ui

Écrit le 18 novembre 2026, à partir des pages d'accueil des trois dépôts et des notes de la 0.8.0 de gpui-kit. Rien n'a
été lu dans le code de NSH ni de gpui-kit 0.9.x : les lots ci-dessous commencent par le vérifier.

## 1. Ce qui a été écarté

- **`vercel-labs/ui`.** Bibliothèque web (React, Vue, Svelte) : rien n'est portable en Rust ni dans GPUI. Ses règles de
  focus et de clavier ne servent que de liste de contrôle pour `ui-kit` ; aucun lot.
- **`gpui-fast`**, le backend de rendu alternatif de gpui-kit. Le patch D5 vise `gpui-pre-apple` et ne s'y appliquerait
  pas. Écarté tant que D5 existe.
- **Le système de panneaux (dock) de gpui-kit.** Rien dans l'app n'en demande avant la phase 5 : pas de lot maintenant.

## 2. Lots

### N1. Liste virtualisée pour la grille de vignettes — 1 j, hors ligne

- **Pourquoi.** La phase 5 doit montrer 100 000 vignettes. `gpui-base` 0.9.1 annonce des listes et des tableaux
  virtualisés à hauteurs variables ; `ui-kit/src/table.rs` est notre propre tableau. Mieux vaut savoir avant la phase 5
  lequel tient.
- **Travail.** Lire le code de `gpui-base` 0.9.1 déjà présent dans le cache de Cargo (aucun téléchargement). Écrire
  dans `ui-kit` une grille de test sur 100 000 cellules factices, derrière l'API de `ui-kit` (jamais `gpui_base`
  directement, AGENTS.md). Mesurer : temps de la première image, mémoire, défilement à la molette et au clavier,
  nombre de nœuds d'accessibilité créés.
- **Fait quand.** Un rapport JSON publié (p50, p95, p99, maximum, nombre d'échantillons, durée, SHA, machine) et une
  recommandation écrite : liste de `gpui-base`, tableau de `ui-kit` étendu, ou grille maison. Les nœuds
  d'accessibilité sont comptés : une grille qui en crée 100 000 est refusée.
- **Zone.** `crates/ui-kit/**`, `artifacts/v2/`, ce plan. Aucun autre crate.

### N2. Spike Native Shell (D16) — 3 j au plus, sur une branche jamais fusionnée

- **Pourquoi.** NSH dessine avec les vues natives de chaque OS et s'embarque dans une app GPUI (`nsh-platform-gpui`).
  Sur macOS, cela pourrait supprimer nos contournements d'accessibilité et le patch D5.
- **Travail.** Les sept questions de la piste E du plan d'amélioration, plus trois ajoutées ici :
  1. Une vue native AppKit peut-elle héberger notre `CAMetalLayer` HDR comme vue enfant, sans couture au
     redimensionnement et sans patch de GPUI ?
  2. Le HDR/EDR est-il conservé dans une vue native ?
  3. Le dump `NSAccessibility` et le parcours de focus (`ax-focus`) deviennent-ils plus simples, ou plus fragiles ?
- **Fait quand.** Un rapport avec les dix réponses et une recommandation. Un non à la question 1 ou 5 clôt le spike.
- **Ce lot télécharge** NSH (clone Git ou crates) et ses dépendances : accord explicite demandé avant, comme pour C4.
- **Zone.** Un worktree à part, une branche `codex/spike-native-shell`, jamais fusionnée, jamais poussée.

## 3. Ordre

N1 et N2 touchent des fichiers disjoints et peuvent aller en parallèle. N1 ne dépend de rien ; N2 dépend de l'accord de
téléchargement.

## 4. Règles pour l'exécutant

Celles de `AGENTS.md`, et en particulier :

- Rien n'est poussé. Pas de GitHub Actions ni d'autre exécuteur hébergé.
- Tout passe par Portly : `portly temp '<commande>' --path <dossier absolu> --timeout 30m`, puis `portly wait`.
- Avant de rendre la main : `cargo fmt`, `cargo --offline v2-clippy`, `cargo --offline v2-test`, `npm run format:check`.
  Un test instable reste rouge.
- Les artefacts ne contiennent ni chemin local, ni secret, ni octet d'image.
- Le V1 est gelé : aucun fichier de `apps/desktop`, de `packages/` ni des crates de sa fermeture.
- Un rapport d'un paragraphe en tête, puis les chiffres bruts : `artifacts/v2/<lot>-<date>/report.md`.
- Arrêt et question à l'utilisateur dès qu'un fichier hors de la zone ou une décision humaine est nécessaire.

## Résultat N1 du 19 novembre

Pour les vignettes de hauteur fixe, étendre le tableau uniforme de ui-kit. Les trente-deux parcours ont atteint les deux extrémités de la grille. Le maximum observé est de 411 nœuds AX pour cette variante et de 428 pour la liste variable. Les échecs de transport restent consignés dans le bilan local. [Rapport N1](../../artifacts/v2/n1-2026-11-18/report.md)
