# Cardboard Maker

**English** | [Français](#français)

Turns a 3D object into a pattern to print or laser cut, with numbered glue tabs to put it back together in cardboard.

![Cardboard Maker: the model in 3D on the left, its flat pattern on the right](docs/images/cardboard-maker.png)

The interface speaks English, French, Spanish, Portuguese, German, Italian, Russian, Chinese, Japanese and Arabic. It starts
in the language of your computer; the tile at the top right changes it. Its three steps:

1. **Model**: open an OBJ, STL or GLB file, pick an example, or describe the object to an AI. A slider reduces
   the number of triangles.
2. **Pattern**: size of the object, sheet or machine bed, glue tabs. Pieces too large for the sheet are split
   automatically. Click a fold to cut there, click an edge to join it back.
3. **Output**: flat as PDF, SVG, EPS or DXF; in volume as STL or OBJ. The pattern comes **already colored**
   or **to color in** (outlines, folds and numbers only).

Two edges with the same number are glued together. Always print at 100%.
Dashes: mountain fold. Dash-dot: valley fold. Solid line: cut.
In laser style: red cuts, blue is a mountain fold, green a valley fold, black engraves.

## Install

GitHub builds the applications: **Actions** tab, "Cardboard Maker" workflow, latest successful run, *Artifacts* section
(you need to be signed in to GitHub). A `v…` tag also publishes them under *Releases*.

- **Windows**: `Cardboard Maker.exe`, nothing to install. The application is not signed, so SmartScreen warns you the
  first time: *More info*, then *Run anyway*.
- **macOS** (Intel and Apple Silicon): unzip, drag the app to *Applications*, open it. It is not signed by Apple, so
  macOS blocks it the first time: *System Settings > Privacy & Security > Open Anyway*.

The window is an Edge or Chrome window without an address bar, or else a tab in your browser. The application quits by
itself a few seconds after you close it.

Without installing anything: download [`web/cardboard-maker.html`](web/cardboard-maker.html) and double-click it. It
works offline and has everything except the AI.

## The AI

The application uses your own key: Anthropic, OpenAI, Google Gemini, Mistral, OpenRouter, or an OpenAI-compatible server
(Ollama, LM Studio). The model must be able to use tools; models that can see images do better, because the AI looks at
what it is modeling. Your provider bills each creation; the number of tokens is shown at the end.

The key goes from your computer to the provider you chose, and nowhere else. It is forgotten when you quit, unless you
tick *Keep the key on this computer*: it is then written as plain text in a file of
your user account (`%APPDATA%\Cardboard Maker` or `~/Library/Application Support/Cardboard Maker`).

## With an agent (MCP)

This repository also contains [Forgeron MCP](docs/FORGERON.md), the low-poly modeler it is built on, with four more
tools: `import_model`, `unfold`, `export_papercraft` and `cardboard_maker` (opens the current object in the interface).

```sh
cargo build --release -p forgeron-mcp
```

## Limits

- Volumes that go through each other are unfolded separately: you glue them against one another.
- Edges of a few millimeters have no room for a tab; the application tells you how many there are.
- Pieces cannot be moved by hand on the sheet.
- The thickness of the cardboard is not compensated: for thick board, make the object larger.

## Develop

```sh
cargo run -p cardboard-maker          # the application
python3 scripts/build_page.py         # after a change in web/ or crates/fm-papercraft
cargo test --workspace
```

| Folder | Content |
| --- | --- |
| `crates/fm-papercraft` | unfolding, glue tabs, nesting, exports |
| `crates/fm-papercraft-wasm` | the same engine for the page |
| `crates/cardboard-maker` | the application and the AI |
| `web` | the interface, assembled into a single page by `scripts/build_page.py` |
| `web/lang` | the words of the interface, one file per language |
| `crates/fm-*` | Forgeron MCP |

## License

MIT. Based on [forgeron-mcp](https://github.com/jsellam/forgeron-mcp) by jsellam (MIT). Fonts: Big Shoulders Stencil,
Barlow Semi Condensed and Oswald, under the OFL (`web/fonts`).

---

# Français

Transforme un objet 3D en patron à imprimer ou à découper au laser, avec des languettes numérotées
pour le remonter en carton.

L'interface existe en anglais, français, espagnol, portugais, allemand, italien, russe, chinois, japonais et arabe. Elle
s'ouvre dans la langue de l'ordinateur ; la case en haut à droite permet d'en changer. Ses trois étapes :

1. **Modèle** : ouvre un fichier OBJ, STL ou GLB, prends un exemple, ou décris l'objet à une IA. Un curseur
   réduit le nombre de triangles.
2. **Patron** : taille de l'objet, feuille ou plateau de la machine, languettes. Les pièces trop grandes pour la
   feuille sont séparées toutes seules. Clique sur un pli pour couper à cet endroit, sur un bord pour recoller.
3. **Sortie** : à plat en PDF, SVG, EPS ou DXF ; en volume en STL ou OBJ. Le patron existe en version **déjà
   coloriée** ou **à colorier** (contours, plis et numéros seulement).

Deux bords qui portent le même numéro se collent ensemble. Imprime toujours à 100 %.
Tirets : pli montagne. Tiret-point : pli vallée. Trait plein : coupe.
En style laser : rouge couper, bleu pli montagne, vert pli vallée, noir graver.

## Installer

Les applications sont construites par GitHub : onglet **Actions**, workflow « Cardboard Maker », dernière exécution
réussie, section *Artifacts* (il faut être connecté à GitHub). Un tag `v…` les publie aussi dans *Releases*.

- **Windows** : `Cardboard Maker.exe`, rien à installer. L'application n'est pas signée, donc SmartScreen prévient au
  premier lancement : *Informations complémentaires*, puis *Exécuter quand même*.
- **macOS** (Intel et Apple Silicon) : décompresse, glisse l'app dans *Applications*, ouvre-la. Elle n'est pas signée
  par Apple, donc macOS la bloque la première fois : *Réglages Système > Confidentialité et sécurité > Ouvrir quand même*.

La fenêtre est celle d'Edge ou de Chrome, sans barre d'adresse, ou à défaut un onglet du navigateur. L'application se
ferme toute seule quelques secondes après la fenêtre.

Sans rien installer : [`web/cardboard-maker.html`](web/cardboard-maker.html) se télécharge et s'ouvre d'un double-clic,
même hors ligne. Il ne lui manque que l'IA.

## L'IA

L'application marche avec ta propre clé : Anthropic, OpenAI, Google Gemini, Mistral, OpenRouter, ou un serveur
compatible OpenAI (Ollama, LM Studio). Le modèle doit savoir utiliser des outils ; ceux qui voient les images
travaillent mieux, car l'IA regarde ce qu'elle modélise. Chaque création est facturée par ton fournisseur ; le nombre
de jetons s'affiche à la fin.

La clé part de ton ordinateur vers le fournisseur choisi, et nulle part ailleurs. Elle est oubliée à la fermeture, sauf
si tu coches « Garder la clé sur cet ordinateur » : elle est alors écrite en clair dans un fichier de ton compte
(`%APPDATA%\Cardboard Maker` ou `~/Library/Application Support/Cardboard Maker`).

## Avec un agent (MCP)

Le dépôt contient aussi [Forgeron MCP](docs/FORGERON.md), le modeleur low poly qui sert de base, avec quatre outils en
plus : `import_model`, `unfold`, `export_papercraft` et `cardboard_maker` (ouvre l'objet en cours dans l'interface).

```sh
cargo build --release -p forgeron-mcp
```

## Limites

- Des volumes qui se traversent sont dépliés séparément : il faut les coller l'un contre l'autre.
- Les arêtes de quelques millimètres n'ont pas la place d'une languette ; l'application en donne le nombre.
- On ne déplace pas les pièces à la main sur la feuille.
- L'épaisseur du carton n'est pas compensée : pour du carton épais, agrandis l'objet.

## Développer

```sh
cargo run -p cardboard-maker          # l'application
python3 scripts/build_page.py         # après un changement dans web/ ou crates/fm-papercraft
cargo test --workspace
```

| Dossier | Contenu |
| --- | --- |
| `crates/fm-papercraft` | dépliage, languettes, placement, exports |
| `crates/fm-papercraft-wasm` | le même moteur pour la page |
| `crates/cardboard-maker` | l'application et l'IA |
| `web` | l'interface, réunie en une seule page par `scripts/build_page.py` |
| `web/lang` | les textes de l'interface, un fichier par langue |
| `crates/fm-*` | Forgeron MCP |

## Licence

MIT. Fondé sur [forgeron-mcp](https://github.com/jsellam/forgeron-mcp) de jsellam (MIT). Polices Big Shoulders Stencil,
Barlow Semi Condensed et Oswald, sous licence OFL (`web/fonts`).
