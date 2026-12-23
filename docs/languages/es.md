# PDF Editor Offline

**Un editor de PDF gratuito para tu ordenador. Funciona sin cuenta y nunca envía tus archivos a ningún sitio.**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![Ver la película: un minuto, en inglés, con sonido](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![Clic en un párrafo de un PDF y una frase nueva escrita con el teclado. Las líneas se ajustan y siguen justificadas](../assets/edit-text-2026-12-23.gif)

Haz clic en un párrafo y escribe. Las líneas se ajustan y se alinean como antes, con la fuente del documento. El archivo original no cambia: siempre guardas una copia nueva.

## Qué hace

| | |
| --- | --- |
| **Editar texto** | Cambiar, dar formato, mover o borrar párrafos, títulos y celdas de tablas. Reemplazar una palabra en todo el documento. |
| **Añadir** | Texto, dibujos, imágenes, una firma dibujada o escrita, números de página, encabezados y pies de página, marcas de agua. |
| **Comentar** | Resaltar, subrayar o tachar palabras, poner notas y ver todos los comentarios en una lista. |
| **Ordenar páginas** | Arrastrar, girar, duplicar, borrar, extraer, recortar, insertar páginas de otro PDF, unir y dividir. Los marcadores, enlaces y campos de formulario siguen a sus páginas. |
| **Rellenar formularios** | Hacer clic en un campo de la página y escribir: textos, casillas y listas. El formulario terminado se puede acoplar a la página. |
| **Censurar** | Cubrir para siempre nombres, direcciones de correo o zonas. No queda nada debajo de los recuadros y la copia terminada se comprueba. |
| **Proteger** | Guardar una copia con contraseña (AES-256), o sin ella si la conoces. Quitar datos ocultos. |
| **Leer escaneos** | Hacer que se pueda buscar en páginas escaneadas con [Tesseract](https://github.com/tesseract-ocr/tesseract), en tu propio ordenador. |
| **Exportar** | Páginas como PNG o JPEG, las imágenes del archivo, el texto como Markdown o texto sin formato. Crear un PDF a partir de imágenes. Reducir un archivo y comparar su tamaño antes y después. |
| **Orientarse** | Búsqueda, marcadores, enlaces, páginas continuas, pestañas, búsqueda de comandos con <kbd>Ctrl</kbd>+<kbd>K</kbd>, tema claro y oscuro. |

Todos los cambios se pueden deshacer. Los archivos dañados se reparan en memoria cuando es posible, y el trabajo sin guardar se puede recuperar tras un cierre inesperado.

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="Cubrir todos los lugares donde aparece un nombre"><br>Cubrir todos los lugares donde aparece un nombre</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="Ordenar las páginas en una vista general"><br>Ordenar las páginas en una vista general</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="Buscar y copiar el texto de un escaneo"><br>Buscar y copiar el texto de un escaneo</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="El tema oscuro"><br>El tema oscuro</td>
</tr>
</table>

Las imágenes muestran el programa real en Linux con los [documentos de ejemplo](../../examples/sample_pdfs) de este repositorio. La interfaz del programa está en inglés.

## Instalar

**Programa de escritorio.** Todavía no se ofrece como descarga. Puedes [compilarlo](#build) con una orden o [crear un paquete](../../packaging/README.md): `.deb` o AppImage para Linux, `.msi` o `.zip` para Windows, `.dmg` para macOS.

**Línea de comandos.** Para macOS, Windows y Linux:

```sh
npm install --global pdf-editor-offline
```

La instalación necesita Node.js 22 o posterior. También puedes [descargar solo el programa](https://github.com/OthmaneBlial/pdf-editor-offline/releases) y usarlo sin Node.js. El [registro de cambios](../../CHANGELOG.md) recoge las novedades.

## Usar la línea de comandos

Estas órdenes funcionan con el código de este repositorio:

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

Cada orden escribe un archivo nuevo y nunca reemplaza otro. Añade `--dry-run` para comprobar sin escribir. [Todas las órdenes](../../apps/cli/README.md) (en inglés)

## Límites

Esto es una versión preliminar. Guarda copias y revísalas antes de confiar en ellas.

- El texto de derecha a izquierda o vertical no se puede editar. El texto de un escaneo se puede leer, pero no editar.
- Cuando un párrafo crece, el texto de debajo no baja.
- Las firmas son dibujos. No son certificados ni demuestran quién firmó.
- Los documentos firmados se abren solo para lectura.
- Las páginas censuradas pasan a ser imágenes: su texto se puede buscar, pero no editar.
- Los paquetes no llevan firma de desarrollador, así que Windows y macOS avisan la primera vez que se abren.

[Todos los límites conocidos](../KNOWN_LIMITATIONS.md) (en inglés)

<a id="build"></a>

## Compilar y ejecutar

Necesitas Rust 1.95 o posterior. En Linux, instala antes las [bibliotecas del sistema](../../.github/workflows/rust.yml) que indica el archivo de compilación.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` compila el programa de línea de comandos.

## Privacidad y seguridad

- Los documentos se abren, cambian y guardan en tu ordenador, sin subidas, cuentas ni estadísticas de uso. [Privacidad](../PRIVACY.md)
- Cada paso se ejecuta en un proceso separado con límites de tiempo y memoria. [Modelo de amenazas](../THREAT_MODEL.md)
- Las copias de recuperación quedan en una carpeta privada de tu disco hasta que las borres. [Recuperación](../DESKTOP_RECOVERY.md)

Los archivos guardados también se comprueban con qpdf y Poppler, dos programas de PDF independientes. [Estado y pruebas](../RUST_STATUS.md)

## Ayudar

¿Un archivo no funciona? [Abre una incidencia](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose) con un documento pequeño inventado, nunca uno privado.
También se agradecen las correcciones de traducción y los cambios pequeños: consulta [cómo contribuir](../../.github/CONTRIBUTING.md) y la [hoja de ruta](../../ROADMAP.md).

[Licencia MIT](../../LICENSE). Las fuentes y bibliotecas incluidas conservan sus propios avisos.
