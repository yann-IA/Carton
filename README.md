# Cardboard Maker

Transforme un objet 3D en patron à imprimer ou à découper au laser, avec des languettes numérotées
pour le remonter en carton.

![Cardboard Maker](docs/images/cardboard-maker.png)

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

Les applications sont construites par GitHub : onglet **Actions**, workflow « Cardboard Maker », dernière exécution,
section *Artifacts*. Un tag `v…` les publie aussi dans *Releases*.

- **Windows** : `Cardboard Maker.exe`, rien à installer. L'application n'est pas signée, donc SmartScreen prévient au
  premier lancement : *Informations complémentaires*, puis *Exécuter quand même*.
- **macOS** (Intel et Apple Silicon) : décompresse, glisse l'app dans *Applications*, ouvre-la. Elle n'est pas signée
  par Apple, donc macOS la bloque la première fois : *Réglages Système > Confidentialité et sécurité > Ouvrir quand même*.

La fenêtre est celle d'Edge ou de Chrome, sans barre d'adresse, ou à défaut un onglet du navigateur. L'application se
ferme toute seule quelques secondes après la fenêtre.

Sans rien installer : [`web/cardboard-maker.html`](web/cardboard-maker.html) s'ouvre d'un double-clic et marche hors
ligne. Il ne lui manque que l'IA.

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
| `crates/fm-*` | Forgeron MCP |

## Licence

MIT. Fondé sur [forgeron-mcp](https://github.com/jsellam/forgeron-mcp) de jsellam (MIT). Polices Big Shoulders Stencil
et Barlow Semi Condensed, sous licence OFL (`web/fonts`).
