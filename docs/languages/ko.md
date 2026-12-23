# PDF Editor Offline

**내 컴퓨터에서 실행되는 무료 PDF 편집기입니다. 계정이 필요 없고 파일을 어디에도 보내지 않습니다.**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![영상 보기: 1분, 영어, 소리 있음](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![PDF의 문단을 클릭하고 새 문장을 입력하는 모습. 줄이 자동으로 바뀌고 양쪽 맞춤이 유지됩니다](../assets/edit-text-2026-12-23.gif)

문단을 클릭하고 바로 입력하세요. 줄바꿈과 정렬은 원래대로 유지되고 문서의 글꼴이 사용됩니다. 원본 파일은 바뀌지 않으며, 항상 새 사본으로 저장합니다.

## 주요 기능

| | |
| --- | --- |
| **텍스트 편집** | 문단, 제목, 표의 칸을 바꾸고, 서식을 지정하고, 옮기거나 삭제합니다. 문서 전체에서 단어를 바꿉니다. |
| **추가** | 텍스트, 그림, 이미지, 직접 그리거나 입력한 서명, 쪽 번호, 머리글과 바닥글, 워터마크. |
| **주석** | 단어에 형광펜, 밑줄, 취소선을 넣고, 메모를 붙이고, 모든 주석을 한 목록에서 봅니다. |
| **페이지 정리** | 끌어서 옮기기, 회전, 복제, 삭제, 추출, 자르기, 다른 PDF의 페이지 삽입, 병합과 분할. 책갈피, 링크, 양식 필드는 해당 페이지를 따라갑니다. |
| **양식 작성** | 페이지에서 필드를 클릭해 입력: 텍스트, 확인란, 목록. 작성한 양식은 페이지 내용으로 고정할 수 있습니다. |
| **가리기** | 이름, 이메일 주소 또는 영역을 영구적으로 가립니다. 검은 상자 아래에는 아무것도 남지 않으며, 완성된 사본을 다시 검사합니다. |
| **보호** | 암호가 있는 사본(AES-256)을 저장합니다. 암호를 알고 있으면 암호 없는 사본도 저장할 수 있습니다. 숨은 데이터를 제거합니다. |
| **스캔 문서 읽기** | 내 컴퓨터에서 [Tesseract](https://github.com/tesseract-ocr/tesseract)를 사용해 스캔한 페이지를 검색할 수 있게 합니다. |
| **내보내기** | 페이지를 PNG나 JPEG로, 파일 속 이미지를, 텍스트를 마크다운이나 일반 텍스트로 내보냅니다. 이미지로 PDF를 만듭니다. 파일 크기를 줄이고 전후 크기를 비교합니다. |
| **찾아보기** | 검색, 책갈피, 링크, 연속 페이지, 탭, <kbd>Ctrl</kbd>+<kbd>K</kbd> 명령 검색, 밝은 테마와 어두운 테마. |

모든 변경은 되돌릴 수 있습니다. 손상된 파일은 가능하면 메모리에서 복구하고, 프로그램이 갑자기 종료되어도 저장하지 않은 작업을 되살릴 수 있습니다.

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="이름이 적힌 모든 곳을 가리기"><br>이름이 적힌 모든 곳을 가리기</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="한눈에 보며 페이지 정리하기"><br>한눈에 보며 페이지 정리하기</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="스캔 문서의 텍스트를 검색하고 복사하기"><br>스캔 문서의 텍스트를 검색하고 복사하기</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="어두운 테마"><br>어두운 테마</td>
</tr>
</table>

이 그림은 Linux에서 실행한 실제 프로그램이며, 이 저장소의 [예제 문서](../../examples/sample_pdfs)를 사용했습니다. 프로그램 화면은 영어입니다.

## 설치

**데스크톱 프로그램.** 아직 다운로드로 제공하지 않습니다. 명령 하나로 [직접 빌드](#build)하거나 [패키지를 만들 수](../../packaging/README.md) 있습니다. Linux는 `.deb` 또는 AppImage, Windows는 `.msi` 또는 `.zip`, macOS는 `.dmg`입니다.

**명령줄.** macOS, Windows, Linux용입니다.

```sh
npm install --global pdf-editor-offline
```

설치에는 Node.js 22 이상이 필요합니다. [프로그램만 내려받으면](https://github.com/OthmaneBlial/pdf-editor-offline/releases) Node.js 없이 실행할 수 있습니다. 새로운 내용은 [변경 기록](../../CHANGELOG.md)에 있습니다.

## 명령줄 사용하기

다음 명령은 이 저장소의 소스에서 사용할 수 있습니다.

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

명령은 새 파일을 만들며 기존 파일을 절대 덮어쓰지 않습니다. `--dry-run`을 붙이면 저장하지 않고 확인만 합니다. [모든 명령](../../apps/cli/README.md)(영어)

## 제한 사항

미리보기 버전입니다. 사본을 저장하고, 사용하기 전에 결과를 확인하세요.

- 오른쪽에서 왼쪽으로 쓰는 텍스트와 세로쓰기 텍스트는 편집할 수 없습니다. 스캔 문서의 텍스트는 읽을 수만 있고 편집할 수 없습니다.
- 문단이 길어져도 아래 텍스트는 내려가지 않습니다.
- 서명은 그림입니다. 인증서가 아니며 누가 서명했는지 증명하지 않습니다.
- 서명된 문서는 읽기 전용으로 열립니다.
- 가린 페이지는 이미지가 됩니다. 텍스트를 검색할 수는 있지만 편집할 수는 없습니다.
- 패키지에 개발자 서명이 없어서 처음 실행할 때 Windows와 macOS가 경고를 표시합니다.

[알려진 모든 제한 사항](../KNOWN_LIMITATIONS.md)(영어)

<a id="build"></a>

## 빌드 및 실행

Rust 1.95 이상이 필요합니다. Linux에서는 먼저 빌드 파일에 적힌 [시스템 라이브러리](../../.github/workflows/rust.yml)를 설치하세요.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli`는 명령줄 프로그램을 빌드합니다.

## 개인정보와 안전

- 문서는 내 컴퓨터에서 열리고, 수정되고, 저장됩니다. 업로드, 계정, 사용 통계가 없습니다. [개인정보](../PRIVACY.md)
- 각 단계는 시간과 메모리가 제한된 별도 프로세스에서 실행됩니다. [위협 모델](../THREAT_MODEL.md)
- 복구 사본은 삭제할 때까지 디스크의 비공개 폴더에 남습니다. [복구](../DESKTOP_RECOVERY.md)

저장된 파일은 독립적인 PDF 프로그램인 qpdf와 Poppler로도 검사합니다. [상태와 근거](../RUST_STATUS.md)

## 참여하기

작동하지 않는 파일이 있나요? 꾸며낸 작은 문서와 함께 [이슈를 등록해 주세요](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose). 개인 문서는 올리지 마세요.
번역 수정과 작은 변경도 환영합니다. [기여 안내](../../.github/CONTRIBUTING.md)와 [로드맵](../../ROADMAP.md)을 참고하세요.

[MIT 라이선스](../../LICENSE). 포함된 글꼴과 라이브러리에는 각각의 고지가 적용됩니다.
