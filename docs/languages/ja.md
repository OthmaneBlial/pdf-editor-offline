# PDF Editor Offline

**自分のパソコンで動く無料の PDF エディターです。アカウントは不要で、ファイルをどこにも送信しません。**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![動画を見る：1 分、英語、音声あり](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![PDF の段落をクリックして新しい文を入力する様子。行は折り返され、両端揃えのまま保たれます](../assets/edit-text-2026-12-23.gif)

段落をクリックして、そのまま入力できます。行の折り返しと揃えは元のまま、文書のフォントが使われます。元のファイルは変わりません。保存は常に新しいコピーになります。

## できること

| | |
| --- | --- |
| **テキストの編集** | 段落、見出し、表のセルの変更、書式設定、移動、削除。文書全体での語句の置き換え。 |
| **追加** | テキスト、図形、画像、手書きまたは入力した署名、ページ番号、ヘッダーとフッター、透かし。 |
| **コメント** | 文字のハイライト、下線、取り消し線、付箋。すべてのコメントを一覧で確認。 |
| **ページの整理** | ドラッグ、回転、複製、削除、抽出、トリミング、別の PDF のページの挿入、結合、分割。しおり、リンク、フォームの項目はページと一緒に移動します。 |
| **フォームの入力** | ページ上の欄をクリックして入力：テキスト、チェックボックス、リスト。入力後はページの内容として固定できます。 |
| **墨消し** | 名前、メールアドレス、指定した範囲を完全に消します。黒い枠の下には何も残らず、完成したコピーも検査します。 |
| **保護** | パスワード付きのコピー（AES-256）を保存。パスワードを知っていれば、パスワードなしのコピーも保存できます。隠れたデータの削除。 |
| **スキャンの文字認識** | [Tesseract](https://github.com/tesseract-ocr/tesseract) を使い、自分のパソコン上でスキャンしたページを検索できるようにします。 |
| **書き出し** | ページを PNG や JPEG に、ファイル内の画像を取り出し、テキストを Markdown やプレーンテキストに。画像から PDF を作成。ファイルを小さくし、前後のサイズを比較。 |
| **探す・見る** | 検索、しおり、リンク、連続ページ、タブ、<kbd>Ctrl</kbd>+<kbd>K</kbd> でのコマンド検索、ライトとダークのテーマ。 |

すべての変更は元に戻せます。壊れたファイルは可能な場合メモリ上で修復され、異常終了後も未保存の作業を復元できます。

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="名前が書かれた箇所をすべて隠す"><br>名前が書かれた箇所をすべて隠す</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="一覧でページを整理する"><br>一覧でページを整理する</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="スキャンの文字を検索してコピーする"><br>スキャンの文字を検索してコピーする</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="ダークテーマ"><br>ダークテーマ</td>
</tr>
</table>

画像は Linux で動く実際のプログラムで、このリポジトリの[サンプル文書](../../examples/sample_pdfs)を使っています。プログラムの表示は英語です。

## インストール

**デスクトップ版。** ダウンロードはまだ公開していません。コマンド 1 つで[ビルド](#build)するか、[パッケージを作成](../../packaging/README.md)できます。Linux は `.deb` または AppImage、Windows は `.msi` または `.zip`、macOS は `.dmg` です。

**コマンドライン版。** macOS、Windows、Linux に対応しています。

```sh
npm install --global pdf-editor-offline
```

インストールには Node.js 22 以降が必要です。[プログラムだけをダウンロード](https://github.com/OthmaneBlial/pdf-editor-offline/releases)すれば Node.js なしで使えます。新しい点は[変更履歴](../../CHANGELOG.md)をご覧ください。

## コマンドラインで使う

次のコマンドは、このリポジトリのソースで使えます。

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

コマンドは新しいファイルを書き出し、既存のファイルを置き換えることはありません。`--dry-run` を付けると、書き込まずに確認だけ行います。[すべてのコマンド](../../apps/cli/README.md)（英語）

## 制限

これはプレビュー版です。コピーを保存し、内容を確認してからお使いください。

- 右から左に書く文字と縦書きの文字は編集できません。スキャンの文字は読み取れますが、編集はできません。
- 段落が長くなっても、下のテキストは移動しません。
- 署名は図形です。電子証明書ではなく、署名者を証明しません。
- 署名済みの文書は読み取り専用で開きます。
- 墨消ししたページは画像になります。文字の検索はできますが、編集はできません。
- パッケージには開発者の署名がないため、初回起動時に Windows と macOS が警告を表示します。

[既知の制限の一覧](../KNOWN_LIMITATIONS.md)（英語）

<a id="build"></a>

## ビルドと起動

Rust 1.95 以降が必要です。Linux では、先にビルド用ファイルに書かれた[システムライブラリ](../../.github/workflows/rust.yml)をインストールしてください。

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` でコマンドライン版をビルドします。

## プライバシーと安全性

- 文書を開く、変更する、保存する作業はすべて自分のパソコン上で行われます。アップロード、アカウント、利用統計はありません。[プライバシー](../PRIVACY.md)
- 各処理は、時間とメモリを制限した別プロセスで実行されます。[脅威モデル](../THREAT_MODEL.md)
- 復元用のコピーは、削除するまでディスク上の非公開フォルダーに残ります。[復元](../DESKTOP_RECOVERY.md)

保存したファイルは、独立した 2 つの PDF プログラム qpdf と Poppler でも検査しています。[状況と検証結果](../RUST_STATUS.md)

## 協力する

うまく動かないファイルがあれば、架空の小さな文書を付けて[報告してください](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose)。個人の文書は送らないでください。
翻訳の修正や小さな変更も歓迎します。[貢献の手引き](../../.github/CONTRIBUTING.md)と[ロードマップ](../../ROADMAP.md)をご覧ください。

[MIT ライセンス](../../LICENSE)。同梱のフォントとライブラリには、それぞれの表示が適用されます。
