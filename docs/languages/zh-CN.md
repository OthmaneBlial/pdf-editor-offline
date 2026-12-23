# PDF Editor Offline

**一款在本机运行的免费 PDF 编辑器。无需账号，也绝不会把你的文件发送到任何地方。**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![观看影片：一分钟，英语，有声](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![点击 PDF 中的一个段落并输入新的句子，文字自动换行并保持两端对齐](../assets/edit-text-2026-12-23.gif)

点击一个段落，直接输入。文字会像原来一样换行和对齐，并沿用文档本身的字体。原始文件不会改变：保存时总是生成新的副本。

## 功能

| | |
| --- | --- |
| **编辑文字** | 修改、设置格式、移动或删除段落、标题和表格单元格。在整个文档中替换某个词。 |
| **添加内容** | 文字、绘图、图片、手绘或键入的签名、页码、页眉页脚、水印。 |
| **批注** | 给文字加高亮、下划线或删除线，添加便笺，并在一个列表中查看所有批注。 |
| **整理页面** | 拖动、旋转、复制、删除、提取、裁剪，插入其他 PDF 的页面，合并与拆分。书签、链接和表单域会跟随所在页面。 |
| **填写表单** | 在页面上点击字段并输入：文本、复选框和列表。填好的表单可以固定为页面内容。 |
| **涂黑遮盖** | 永久遮盖姓名、电子邮件地址或指定区域。黑框下面不会留下任何内容，完成的副本会再次检查。 |
| **保护** | 保存带密码的副本（AES-256）；如果你知道密码，也可以保存不带密码的副本。清除隐藏数据。 |
| **识别扫描件** | 在自己的电脑上用 [Tesseract](https://github.com/tesseract-ocr/tesseract) 让扫描页面可以搜索。 |
| **导出** | 把页面导出为 PNG 或 JPEG，导出文件中的图片，把文字导出为 Markdown 或纯文本。用图片制作 PDF。减小文件，并比较前后的大小。 |
| **查找与浏览** | 搜索、书签、链接、连续页面、标签页，用 <kbd>Ctrl</kbd>+<kbd>K</kbd> 搜索命令，浅色和深色主题。 |

每一步修改都可以撤销。损坏的文件会尽可能在内存中修复，程序崩溃后可以恢复未保存的工作。

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="遮盖一个姓名出现的所有位置"><br>遮盖一个姓名出现的所有位置</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="在总览中整理页面"><br>在总览中整理页面</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="搜索和复制扫描件中的文字"><br>搜索和复制扫描件中的文字</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="深色主题"><br>深色主题</td>
</tr>
</table>

以上图片是程序在 Linux 上的真实截图，使用的是本仓库的[示例文档](../../examples/sample_pdfs)。程序界面目前为英文。

## 安装

**桌面程序。** 目前还没有提供下载。你可以用一条命令[自行编译](#build)，或[制作安装包](../../packaging/README.md)：Linux 为 `.deb` 或 AppImage，Windows 为 `.msi` 或 `.zip`，macOS 为 `.dmg`。

**命令行。** 支持 macOS、Windows 和 Linux：

```sh
npm install --global pdf-editor-offline
```

安装需要 Node.js 22 或更高版本。你也可以[单独下载程序](https://github.com/OthmaneBlial/pdf-editor-offline/releases)，无需 Node.js 即可运行。新增内容见[更新日志](../../CHANGELOG.md)。

## 使用命令行

以下命令适用于本仓库的源代码：

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

每条命令都写入新文件，绝不覆盖已有文件。加上 `--dry-run` 只检查而不写入。[全部命令](../../apps/cli/README.md)（英文）

## 限制

这是预览版。请保存副本，并在使用前查看结果。

- 无法编辑从右到左或竖排的文字。扫描件中的文字只能识别，不能编辑。
- 段落变长时，下方的文字不会下移。
- 签名只是图形，不是数字证书，不能证明签名者的身份。
- 已签名的文档只能以只读方式打开。
- 涂黑后的页面会变成图片：文字可以搜索，但不能再编辑。
- 安装包没有开发者签名，因此首次启动时 Windows 和 macOS 会显示警告。

[全部已知限制](../KNOWN_LIMITATIONS.md)（英文）

<a id="build"></a>

## 编译与运行

需要 Rust 1.95 或更高版本。在 Linux 上，请先安装构建文件中列出的[系统库](../../.github/workflows/rust.yml)。

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` 用于编译命令行程序。

## 隐私与安全

- 文档在你的电脑上打开、修改和保存，不上传、不需要账号，也不收集使用统计。[隐私](../PRIVACY.md)
- 每个步骤都在独立进程中运行，并限制时间和内存。[威胁模型](../THREAT_MODEL.md)
- 恢复副本保存在你磁盘上的私有文件夹中，直到你删除它们。[恢复](../DESKTOP_RECOVERY.md)

保存的文件还会用两个独立的 PDF 程序 qpdf 和 Poppler 检查。[状态与证据](../RUST_STATUS.md)

## 参与

有文件无法正常使用？请附上一个虚构的小文档[提交问题](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose)，切勿上传私人文档。
也欢迎修正翻译和提交小改动：参见[贡献指南](../../.github/CONTRIBUTING.md)和[路线图](../../ROADMAP.md)。

[MIT 许可证](../../LICENSE)。随附的字体和库保留各自的声明。
