# PDF Editor Offline

**Um editor de PDF gratuito para o seu computador. Funciona sem conta e nunca envia seus arquivos para lugar nenhum.**

[English](../../README.md) · [Français](fr.md) · [العربية](ar.md) · [Español](es.md) · [Português](pt-BR.md) · [Deutsch](de.md) · [简体中文](zh-CN.md) · [日本語](ja.md) · [한국어](ko.md)

[![Ver o filme: um minuto, em inglês, com som](../assets/film-2026-12-23.jpg)](https://othmaneblial.github.io/pdf-editor-offline/#film)

![Clique em um parágrafo de um PDF e uma frase nova digitada. As linhas se ajustam e continuam justificadas](../assets/edit-text-2026-12-23.gif)

Clique em um parágrafo e digite. As linhas quebram e se alinham como antes, na fonte do documento. O arquivo original não muda: você sempre salva uma nova cópia.

## O que ele faz

| | |
| --- | --- |
| **Editar texto** | Alterar, formatar, mover ou apagar parágrafos, títulos e células de tabelas. Substituir uma palavra em todo o documento. |
| **Adicionar** | Texto, desenhos, imagens, uma assinatura desenhada ou digitada, números de página, cabeçalhos e rodapés, marcas-d'água. |
| **Comentar** | Destacar, sublinhar ou riscar palavras, colocar notas e ver todos os comentários em uma lista. |
| **Organizar páginas** | Arrastar, girar, duplicar, apagar, extrair, recortar, inserir páginas de outro PDF, juntar e dividir. Marcadores, links e campos de formulário acompanham suas páginas. |
| **Preencher formulários** | Clicar em um campo na página e escrever: textos, caixas de seleção e listas. O formulário pronto pode ser achatado na página. |
| **Tarjar** | Cobrir de vez nomes, endereços de e-mail ou áreas. Nada fica por baixo das tarjas, e a cópia pronta é conferida. |
| **Proteger** | Salvar uma cópia com senha (AES-256), ou sem senha se você a souber. Remover dados ocultos. |
| **Ler digitalizações** | Tornar páginas digitalizadas pesquisáveis com o [Tesseract](https://github.com/tesseract-ocr/tesseract), no seu próprio computador. |
| **Exportar** | Páginas em PNG ou JPEG, as imagens do arquivo, o texto em Markdown ou texto simples. Criar um PDF a partir de imagens. Reduzir um arquivo e comparar o tamanho antes e depois. |
| **Encontrar** | Pesquisa, marcadores, links, páginas contínuas, abas, busca de comandos com <kbd>Ctrl</kbd>+<kbd>K</kbd>, tema claro e escuro. |

Toda alteração pode ser desfeita. Arquivos danificados são reparados na memória quando possível, e o trabalho não salvo pode ser recuperado depois de uma falha.

<table>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-redact.png" alt="Cobrir todos os lugares em que um nome aparece"><br>Cobrir todos os lugares em que um nome aparece</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-arrange-pages.png" alt="Organizar as páginas em uma visão geral"><br>Organizar as páginas em uma visão geral</td>
</tr>
<tr>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-read-scans.png" alt="Pesquisar e copiar o texto de uma digitalização"><br>Pesquisar e copiar o texto de uma digitalização</td>
<td width="50%"><img src="../assets/screenshots/native/2026-12-23-dark.png" alt="O tema escuro"><br>O tema escuro</td>
</tr>
</table>

As imagens mostram o programa real no Linux com os [documentos de exemplo](../../examples/sample_pdfs) deste repositório. A interface do programa está em inglês.

## Instalar

**Programa para desktop.** Ainda não está disponível para download. Você pode [compilá-lo](#build) com um comando ou [criar um pacote](../../packaging/README.md): `.deb` ou AppImage para Linux, `.msi` ou `.zip` para Windows, `.dmg` para macOS.

**Linha de comando.** Para macOS, Windows e Linux:

```sh
npm install --global pdf-editor-offline
```

A instalação precisa do Node.js 22 ou mais novo. Você também pode [baixar só o programa](https://github.com/OthmaneBlial/pdf-editor-offline/releases) e usá-lo sem Node.js. O [registro de mudanças](../../CHANGELOG.md) lista as novidades.

## Usar a linha de comando

Estes comandos funcionam com o código deste repositório:

```sh
pdf-editor-offline replace-text report.pdf --find 2025 --replace 2026 -o updated.pdf
pdf-editor-offline merge cover.pdf report.pdf -o complete.pdf
pdf-editor-offline redact-areas letter.pdf --find "Alex Morgan" --emails -o public.pdf
pdf-editor-offline ocr scan.pdf --languages eng+fra -o searchable.pdf
pdf-editor-offline export-pages report.pdf --format jpeg --output-dir pictures
```

Cada comando grava um arquivo novo e nunca substitui outro. Use `--dry-run` para conferir sem gravar. [Todos os comandos](../../apps/cli/README.md) (em inglês)

## Limites

Esta é uma versão prévia. Salve cópias e confira-as antes de confiar nelas.

- Texto da direita para a esquerda ou vertical não pode ser editado. O texto de uma digitalização pode ser lido, mas não editado.
- Quando um parágrafo cresce, o texto abaixo não desce.
- As assinaturas são desenhos. Não são certificados e não provam quem assinou.
- Documentos assinados abrem somente para leitura.
- Páginas tarjadas viram imagens: o texto pode ser pesquisado, mas não editado.
- Os pacotes não têm assinatura de desenvolvedor, por isso o Windows e o macOS avisam na primeira abertura.

[Todos os limites conhecidos](../KNOWN_LIMITATIONS.md) (em inglês)

<a id="build"></a>

## Compilar e executar

É preciso ter o Rust 1.95 ou mais novo. No Linux, instale antes as [bibliotecas do sistema](../../.github/workflows/rust.yml) indicadas no arquivo de compilação.

```sh
git clone https://github.com/OthmaneBlial/pdf-editor-offline.git
cd pdf-editor-offline
cargo run --release --locked -p pdf-editor-offline-native
```

`cargo build --release --locked -p pdf-editor-offline-cli` compila o programa de linha de comando.

## Privacidade e segurança

- Os documentos são abertos, alterados e salvos no seu computador, sem upload, conta ou estatísticas de uso. [Privacidade](../PRIVACY.md)
- Cada etapa roda em um processo separado, com limites de tempo e memória. [Modelo de ameaças](../THREAT_MODEL.md)
- As cópias de recuperação ficam em uma pasta privada do seu disco até você apagá-las. [Recuperação](../DESKTOP_RECOVERY.md)

Os arquivos salvos também são conferidos com qpdf e Poppler, dois programas de PDF independentes. [Situação e evidências](../RUST_STATUS.md)

## Ajudar

Um arquivo não funciona? [Abra uma issue](https://github.com/OthmaneBlial/pdf-editor-offline/issues/new/choose) com um pequeno documento inventado, nunca um documento privado.
Correções de tradução e pequenas mudanças também são bem-vindas: veja [como contribuir](../../.github/CONTRIBUTING.md) e o [roteiro](../../ROADMAP.md).

[Licença MIT](../../LICENSE). As fontes e bibliotecas incluídas mantêm seus próprios avisos.
