# PDF Editor Offline

**Ein kostenloser PDF-Editor für deinen Computer. Er funktioniert ohne Konto und schickt deine Dateien nirgendwohin.**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![Film ansehen: eine Minute, auf Englisch, mit Ton](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![Ein Klick auf einen Absatz in einem PDF, dann wird ein neuer Satz getippt. Die Zeilen brechen um und bleiben im Blocksatz](../assets/edit-text-2026-12-23.gif)

Klicke auf einen Absatz und schreibe. Die Zeilen brechen um und richten sich aus wie zuvor, in der Schrift des Dokuments. Die Originaldatei bleibt, wie sie ist: Du speicherst immer eine neue Kopie.

## Was er kann

| | |
| --- | --- |
| **Text bearbeiten** | Absätze, Titel und Tabellenzellen ändern, gestalten, verschieben oder löschen. Ein Wort im ganzen Dokument ersetzen. |
| **Hinzufügen** | Text, Zeichnungen, Bilder, gezeichnete oder getippte Unterschriften, Seitenzahlen, Kopf- und Fußzeilen, Wasserzeichen. |
| **Kommentieren** | Wörter hervorheben, unterstreichen oder durchstreichen, Notizen setzen und alle Kommentare in einer Liste sehen. |
| **Seiten ordnen** | Ziehen, drehen, verdoppeln, löschen, herauslösen, zuschneiden, Seiten eines anderen PDFs einfügen, zusammenfügen und teilen. Lesezeichen, Links und Formularfelder wandern mit ihren Seiten. |
| **Formulare ausfüllen** | Ein Feld auf der Seite anklicken und schreiben: Texte, Kästchen und Listen. Das fertige Formular lässt sich fest in die Seite übernehmen. |
| **Schwärzen** | Namen, E-Mail-Adressen oder Flächen endgültig abdecken. Unter den Balken bleibt nichts zurück, und die fertige Kopie wird geprüft. |
| **Schützen** | Eine Kopie mit Passwort speichern (AES-256), oder ohne, wenn du das Passwort kennst. Verborgene Daten entfernen. |
| **Scans lesen** | Gescannte Seiten mit [Tesseract](https://github.com/tesseract-ocr/tesseract) auf dem eigenen Computer durchsuchbar machen. |
| **Exportieren** | Seiten als PNG oder JPEG, Bilder aus der Datei, Text als Markdown oder einfacher Text. Ein PDF aus Bildern erstellen. Dateien verkleinern und die Größe vorher und nachher vergleichen. |
| **Sich zurechtfinden** | Suche, Lesezeichen, Links, fortlaufende Seiten, Tabs, Befehlssuche mit <kbd>Strg</kbd>+<kbd>K</kbd>, helles und dunkles Design. |

Jede Änderung lässt sich rückgängig machen. Beschädigte Dateien werden wenn möglich im Speicher repariert, und nach einem Absturz lässt sich ungespeicherte Arbeit wiederherstellen.

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="Jede Stelle abdecken, an der ein Name steht"><br>Jede Stelle abdecken, an der ein Name steht</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="Seiten in einer Übersicht ordnen"><br>Seiten in einer Übersicht ordnen</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="Den Text eines Scans durchsuchen und kopieren"><br>Den Text eines Scans durchsuchen und kopieren</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="Das dunkle Design"><br>Das dunkle Design</td>
</tr>
</table>

Die Bilder zeigen das echte Programm unter Linux mit den [Beispieldokumenten](../../examples/sample_pdfs) aus diesem Repository. Die Oberfläche des Programms ist auf Englisch.

## Installieren

**Desktop-Programm.** Es gibt noch keinen Download. Du kannst es mit einem Befehl [selbst bauen](#build) oder ein [Paket erstellen](../../packaging/README.md): `.deb` oder AppImage für Linux, `.msi` oder `.zip` für Windows, `.dmg` für macOS.

**Befehlszeile.** Für macOS, Windows und Linux:

```sh
npm install --global pdf-editor-offline
```

Die Installation braucht Node.js 22 oder neuer. Du kannst auch [nur das Programm herunterladen](https://github.com/OthmaneBlial/pdf-editor-offline/releases) und es ohne Node.js verwenden. Das [Änderungsprotokoll](../../CHANGELOG.md) nennt die Neuerungen.

## Die Befehlszeile benutzen

Diese Befehle funktionieren mit dem Quelltext aus diesem Repository:

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

Jeder Befehl schreibt eine neue Datei und ersetzt nie eine vorhandene. Mit `--dry-run` wird nur geprüft und nichts geschrieben. [Alle Befehle](../../apps/cli/README.md) (auf Englisch)

## Grenzen

Dies ist eine Vorschauversion. Speichere Kopien und sieh sie dir an, bevor du dich auf sie verlässt.

- Text, der von rechts nach links oder senkrecht läuft, lässt sich nicht bearbeiten. Text in Scans lässt sich lesen, aber nicht bearbeiten.
- Wird ein Absatz länger, rückt der Text darunter nicht nach.
- Unterschriften sind Zeichnungen. Sie sind keine Zertifikate und beweisen nicht, wer unterschrieben hat.
- Signierte Dokumente lassen sich nur lesen.
- Geschwärzte Seiten werden zu Bildern: Ihr Text lässt sich durchsuchen, aber nicht mehr bearbeiten.
- Die Pakete tragen keine Entwicklersignatur. Windows und macOS warnen deshalb beim ersten Start.

[Alle bekannten Grenzen](../KNOWN_LIMITATIONS.md) (auf Englisch)

<a id="build"></a>

## Bauen und starten

Du brauchst Rust 1.95 oder neuer. Installiere unter Linux zuerst die [Systembibliotheken](../../.github/workflows/rust.yml), die in der Build-Datei stehen.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` baut das Programm für die Befehlszeile.

## Datenschutz und Sicherheit

- Dokumente werden auf deinem Computer geöffnet, geändert und gespeichert, ohne Hochladen, Konto oder Nutzungsstatistik. [Datenschutz](../PRIVACY.md)
- Jeder Schritt läuft in einem eigenen Prozess mit Grenzen für Zeit und Speicher. [Bedrohungsmodell](../THREAT_MODEL.md)
- Wiederherstellungskopien bleiben in einem privaten Ordner auf deiner Festplatte, bis du sie löschst. [Wiederherstellung](../DESKTOP_RECOVERY.md)

Gespeicherte Dateien werden zusätzlich mit qpdf und Poppler geprüft, zwei unabhängigen PDF-Programmen. [Stand und Nachweise](../RUST_STATUS.md)

## Mithelfen

Eine Datei funktioniert nicht? [Melde es](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose) mit einem kleinen erfundenen Dokument, nie mit einem privaten.
Auch Korrekturen an den Übersetzungen und kleine Änderungen sind willkommen: siehe [Mitwirken](../../.github/CONTRIBUTING.md) und den [Fahrplan](../../ROADMAP.md).

[MIT-Lizenz](../../LICENSE). Enthaltene Schriften und Bibliotheken behalten ihre eigenen Hinweise.
