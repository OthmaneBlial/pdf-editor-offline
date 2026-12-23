# PDF Editor Offline

**Un éditeur PDF gratuit pour votre ordinateur. Il fonctionne sans compte et n'envoie jamais vos fichiers.**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![Voir le film : une minute, en anglais, avec le son](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![Un clic sur un paragraphe d'un PDF, puis une nouvelle phrase au clavier. Les lignes se replacent et restent justifiées](../assets/edit-text-2026-12-23.gif)

Cliquez sur un paragraphe et écrivez. Les lignes passent à la ligne et s'alignent comme avant, dans la police du document. Le fichier d'origine reste intact : vous enregistrez toujours une nouvelle copie.

## Ce qu'il fait

| | |
| --- | --- |
| **Modifier le texte** | Changer, mettre en forme, déplacer ou supprimer des paragraphes, des titres et des cellules de tableau. Remplacer un mot dans tout le document. |
| **Ajouter** | Du texte, des dessins, des images, une signature dessinée ou tapée, des numéros de page, des en-têtes et pieds de page, un filigrane. |
| **Commenter** | Surligner, souligner ou barrer des mots, poser des notes et voir tous les commentaires dans une liste. |
| **Organiser les pages** | Déplacer à la souris, pivoter, dupliquer, supprimer, extraire, rogner, insérer les pages d'un autre PDF, fusionner et diviser. Signets, liens et champs de formulaire suivent leurs pages. |
| **Remplir un formulaire** | Cliquer sur un champ dans la page et écrire : textes, cases à cocher et listes. Le formulaire terminé peut être aplati. |
| **Caviarder** | Couvrir définitivement des noms, des adresses e-mail ou des zones. Rien ne reste sous les cadres, et la copie finie est contrôlée. |
| **Protéger** | Enregistrer une copie avec mot de passe (AES-256), ou sans si vous le connaissez. Retirer les données cachées. |
| **Lire les scans** | Rendre les pages scannées consultables par la recherche avec [Tesseract](https://github.com/tesseract-ocr/tesseract), sur votre ordinateur. |
| **Exporter** | Les pages en PNG ou JPEG, les images du fichier, le texte en Markdown ou en texte brut. Créer un PDF à partir d'images. Alléger un fichier et comparer sa taille avant et après. |
| **S'y retrouver** | Recherche, signets, liens, pages en continu, onglets, recherche de commandes avec <kbd>Ctrl</kbd>+<kbd>K</kbd>, thèmes clair et sombre. |

Chaque changement peut être annulé. Les fichiers abîmés sont réparés en mémoire quand c'est possible, et le travail non enregistré peut être récupéré après un plantage.

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="Couvrir chaque endroit où un nom est écrit"><br>Couvrir chaque endroit où un nom est écrit</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="Organiser les pages dans une vue d'ensemble"><br>Organiser les pages dans une vue d'ensemble</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="Chercher et copier le texte d'un scan"><br>Chercher et copier le texte d'un scan</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="Le thème sombre"><br>Le thème sombre</td>
</tr>
</table>

Ces images montrent le vrai programme sous Linux, avec les [documents d'exemple](../../examples/sample_pdfs) de ce dépôt. L'interface du programme est en anglais.

## Installer

**Programme de bureau.** Il n'est pas encore proposé au téléchargement. Vous pouvez [le compiler](#build) en une commande, ou [fabriquer un paquet](../../packaging/README.md) : `.deb` ou AppImage pour Linux, `.msi` ou `.zip` pour Windows, `.dmg` pour macOS.

**Ligne de commande.** Pour macOS, Windows et Linux :

```sh
npm install --global pdf-editor-offline
```

L'installation demande Node.js 22 ou plus récent. Vous pouvez aussi [télécharger le programme seul](https://github.com/OthmaneBlial/pdf-editor-offline/releases), sans Node.js. Le [journal des changements](../../CHANGELOG.md) liste les nouveautés.

## Utiliser la ligne de commande

Ces commandes fonctionnent avec le code de ce dépôt :

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

Une commande écrit un nouveau fichier et n'en remplace jamais un. Ajoutez `--dry-run` pour vérifier sans écrire. [Toutes les commandes](../../apps/cli/README.md) (en anglais)

## Limites

Ceci est une préversion. Enregistrez des copies et regardez-les avant de vous y fier.

- Le texte écrit de droite à gauche ou à la verticale ne peut pas être modifié. Le texte d'un scan peut être lu, pas modifié.
- Quand un paragraphe s'allonge, le texte en dessous ne descend pas.
- Les signatures sont des dessins. Ce ne sont pas des certificats et elles ne prouvent pas qui a signé.
- Les documents signés s'ouvrent en lecture seule.
- Les pages caviardées deviennent des images : leur texte se cherche, mais ne se modifie plus.
- Les paquets n'ont pas de signature d'éditeur. Windows et macOS affichent donc un avertissement au premier lancement.

[Toutes les limites connues](../KNOWN_LIMITATIONS.md) (en anglais)

<a id="build"></a>

## Compiler et lancer

Il faut Rust 1.95 ou plus récent. Sous Linux, installez d'abord les [bibliothèques système](../../.github/workflows/rust.yml) indiquées dans le fichier de compilation.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` compile le programme en ligne de commande.

## Vie privée et sécurité

- Les documents sont ouverts, modifiés et enregistrés sur votre ordinateur, sans téléversement, compte ni statistiques d'utilisation. [Vie privée](../PRIVACY.md)
- Chaque étape se déroule dans un processus séparé, limité en temps et en mémoire. [Menaces étudiées](../THREAT_MODEL.md)
- Les copies de récupération restent dans un dossier privé de votre disque jusqu'à ce que vous les supprimiez. [Récupération](../DESKTOP_RECOVERY.md)

Les fichiers enregistrés sont aussi contrôlés avec qpdf et Poppler, deux programmes PDF indépendants. [État et preuves](../RUST_STATUS.md)

## Aider

Un fichier ne fonctionne pas ? [Ouvrez un ticket](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose) avec un petit document inventé, jamais un document privé.
Les corrections de traduction et les petits changements sont aussi les bienvenus : voir [contribuer](../../.github/CONTRIBUTING.md) et la [feuille de route](../../ROADMAP.md).

[Licence MIT](../../LICENSE). Les polices et bibliothèques incluses gardent leurs propres mentions.
