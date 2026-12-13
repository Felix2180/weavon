# Weavon for VS Code

This extension brings Weavon into the editor. You can convert the open document to more than 10 formats, export a PDF with no TeX installed, see lint findings as squiggles in the Problems panel, format Markdown, and write a redline of two versions of a document.

The extension runs the `weavon` program that you already have. It has no npm dependencies, and it passes each file name to `weavon` as one argument with no shell in between, so a file name can never run as a command.

## Install

Install the `weavon` program first. The [integrations guide](https://github.com/weavon/weavon/blob/main/docs/INTEGRATIONS.md) shows each way to get it. Then build the extension package and install it.

```sh
cd plugins/vscode
npx @vscode/vsce package
code --install-extension weavon-0.3.1.vsix
```

## Commands

Open the Command Palette and type Weavon to see the commands.

| Command | What it does |
| --- | --- |
| `Weavon: Convert Current Document...` | Asks for an output format and a file name, then converts the document. |
| `Weavon: Export PDF Without TeX` | Writes a PDF next to the document with the built-in PDF engine. |
| `Weavon: Lint Current Document` | Checks the document and shows each finding in the Problems panel. |
| `Weavon: Format Markdown` | Rewrites the Markdown document in the canonical Weavon form. |
| `Weavon: Semantic Diff Against File...` | Compares an older file with the open document and writes an HTML, Word, PDF or CriticMarkup redline. |

Weavon is also a Markdown formatter. Pick it with Format Document With, or set it as the default formatter for Markdown.

```json
"[markdown]": { "editor.defaultFormatter": "weavon.weavon" }
```

A document with unsaved changes works too. The extension sends the text in the editor to `weavon`, so you see the result of what is on the screen.

## Settings

| Setting | Default | What it does |
| --- | --- | --- |
| `weavon.binaryPath` | `weavon` | The program to run. A plain name is looked up on the PATH. |
| `weavon.lintOnSave` | `true` | Checks Markdown, reStructuredText, Org, LaTeX and HTML documents each time you save them. |

## Develop

The tests run the extension against the real `weavon` program with a small stand-in for the VS Code API.

```sh
WEAVON_BIN="$(command -v weavon)" node --test plugins/vscode/test/extension.test.js
```
