// The Weavon extension for VS Code. It runs the weavon program with
// child_process.execFile and an argument array, so no shell reads a file name.
"use strict";

const vscode = require("vscode");
const { execFile } = require("node:child_process");
const path = require("node:path");

// The Weavon input format of each VS Code language.
const INPUT_FORMATS = Object.freeze({
  markdown: "markdown",
  restructuredtext: "rst",
  org: "org",
  latex: "latex",
  tex: "latex",
  html: "html",
});

// `standalone` adds -s, so HTML and LaTeX outputs are complete documents.
const OUTPUT_FORMATS = Object.freeze([
  { label: "HTML", to: "html", ext: "html", standalone: true },
  { label: "PDF", description: "built-in engine, no TeX", to: "pdf", ext: "pdf", pdf: true },
  { label: "Word", description: "DOCX", to: "docx", ext: "docx" },
  { label: "LaTeX", to: "latex", ext: "tex", standalone: true },
  { label: "EPUB", to: "epub", ext: "epub" },
  { label: "OpenDocument", description: "ODT", to: "odt", ext: "odt" },
  { label: "PowerPoint", description: "PPTX", to: "pptx", ext: "pptx" },
  { label: "CommonMark", to: "commonmark", ext: "md" },
  { label: "GitHub Markdown", to: "gfm", ext: "md" },
  { label: "LLM Markdown", description: "clean Markdown for language models", to: "llm-markdown", ext: "md" },
  { label: "reStructuredText", to: "rst", ext: "rst" },
  { label: "Typst", to: "typst", ext: "typ" },
  { label: "Plain text", to: "plain", ext: "txt" },
]);

const DIFF_FORMATS = Object.freeze([
  { label: "HTML redline", to: "html", ext: "html", standalone: true },
  { label: "Word redline", description: "DOCX with tracked changes", to: "docx", ext: "docx" },
  { label: "PDF redline", to: "pdf", ext: "pdf" },
  { label: "CriticMarkup", to: "criticmarkup", ext: "md" },
]);

const TEXT_EXTENSIONS = new Set(["html", "tex", "md", "rst", "typ", "txt"]);
const MAX_OUTPUT_BYTES = 256 * 1024 * 1024;

/** Runs weavon with `args`. It resolves with the exit code, also when the code is not 0. */
function runWeavon(args, { cwd, input } = {}) {
  const program = vscode.workspace.getConfiguration("weavon").get("binaryPath") || "weavon";
  return new Promise((resolve, reject) => {
    const child = execFile(
      program,
      args,
      { cwd, maxBuffer: MAX_OUTPUT_BYTES, encoding: "utf8", windowsHide: true },
      (error, stdout, stderr) => {
        if (error && typeof error.code !== "number") {
          reject(
            error.code === "ENOENT"
              ? new Error(`Weavon could not start ${program}. Install weavon or set weavon.binaryPath.`)
              : error,
          );
          return;
        }
        resolve({ code: error ? error.code : 0, stdout, stderr });
      },
    );
    child.stdin.on("error", () => {});
    child.stdin.end(input ?? "");
  });
}

/** Returns the arguments and the standard input that read `document`. */
function sourceOf(document) {
  const from = INPUT_FORMATS[document.languageId];
  if (document.isUntitled || document.isDirty) {
    return {
      args: from ? ["-f", from, "-"] : ["-"],
      input: document.getText(),
      cwd: document.isUntitled ? workspaceFolder() : path.dirname(document.uri.fsPath),
    };
  }
  return { args: [document.uri.fsPath], input: undefined, cwd: path.dirname(document.uri.fsPath) };
}

function workspaceFolder() {
  return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
}

function failure(result) {
  const text = (result.stderr || result.stdout).trim();
  return new Error(text || `weavon stopped with exit code ${result.code}.`);
}

const SEVERITIES = Object.freeze({
  error: vscode.DiagnosticSeverity.Error,
  warning: vscode.DiagnosticSeverity.Warning,
  info: vscode.DiagnosticSeverity.Information,
  note: vscode.DiagnosticSeverity.Information,
  help: vscode.DiagnosticSeverity.Hint,
});

/** Turns the JSON findings of weavon lint into VS Code diagnostics. */
function toDiagnostics(findings) {
  return findings.map((finding) => {
    const loc = finding.location ?? {};
    const line = Math.max((loc.start_line ?? 1) - 1, 0);
    const col = Math.max((loc.start_col ?? 1) - 1, 0);
    const endLine = Math.max((loc.end_line ?? loc.start_line ?? 1) - 1, line);
    const endCol = Math.max((loc.end_col ?? loc.start_col ?? 1) - 1, endLine === line ? col + 1 : 0);
    const message = finding.help ? `${finding.message}\n${finding.help}` : finding.message;
    const diagnostic = new vscode.Diagnostic(
      new vscode.Range(line, col, endLine, endCol),
      message,
      SEVERITIES[finding.severity] ?? vscode.DiagnosticSeverity.Warning,
    );
    diagnostic.source = "weavon";
    diagnostic.code = finding.code;
    return diagnostic;
  });
}

const lintGeneration = new Map();
const closedUris = new Set();

function docKey(document) {
  return document.uri?.toString ? document.uri.toString() : String(document.uri?.fsPath ?? "");
}

function markDocumentClosed(document) {
  const key = docKey(document);
  closedUris.add(key);
  lintGeneration.set(key, (lintGeneration.get(key) ?? 0) + 1);
}

async function lintDocument(document, collection, runner = runWeavon) {
  const key = docKey(document);
  closedUris.delete(key);
  const generation = (lintGeneration.get(key) ?? 0) + 1;
  lintGeneration.set(key, generation);
  const version = document.version;
  const source = sourceOf(document);
  const args = ["lint", "--diagnostics=json", "--fail-on", "never"];
  if (document.isUntitled) args.push("--no-check-files");
  const result = await runner([...args, ...source.args], source);
  if (
    document.isClosed ||
    closedUris.has(key) ||
    lintGeneration.get(key) !== generation ||
    (version !== undefined && document.version !== version)
  ) {
    return false;
  }
  if (result.code !== 0) throw failure(result);
  collection.set(document.uri, toDiagnostics(JSON.parse(result.stdout || "[]")));
  return true;
}

/** Returns the formatted text of a Markdown document, or the error of weavon fmt. */
async function formatText(document, originalText = document.getText(), runner = runWeavon) {
  const result = await runner(["fmt", "-"], {
    input: originalText,
    cwd: document.isUntitled ? workspaceFolder() : path.dirname(document.uri.fsPath),
  });
  if (result.code !== 0) throw failure(result);
  return result.stdout;
}

function fullRange(document, text = document.getText()) {
  return new vscode.Range(document.positionAt(0), document.positionAt(text.length));
}

async function formatEdits(document, runner = runWeavon) {
  const version = document.version;
  const originalText = document.getText();
  const range = fullRange(document, originalText);
  const text = await formatText(document, originalText, runner);
  if (document.isClosed || (version !== undefined && document.version !== version)) {
    return [];
  }
  return text === originalText ? [] : [vscode.TextEdit.replace(range, text)];
}

/** Returns the output file next to `document`, or asks for one. */
async function outputFile(document, ext, suffix = "", ask = true) {
  const base = document.isUntitled
    ? path.join(workspaceFolder() ?? "", `untitled${suffix}.${ext}`)
    : path.join(
        path.dirname(document.uri.fsPath),
        `${path.basename(document.uri.fsPath, path.extname(document.uri.fsPath))}${suffix}.${ext}`,
      );
  if (!ask && !document.isUntitled && base !== document.uri.fsPath) return base;
  const uri = await vscode.window.showSaveDialog({ defaultUri: vscode.Uri.file(base) });
  return uri?.fsPath;
}

async function announce(file) {
  const ext = path.extname(file).slice(1);
  const choice = await vscode.window.showInformationMessage(
    `Weavon wrote ${path.basename(file)}.`,
    "Open",
    "Show in Folder",
  );
  const uri = vscode.Uri.file(file);
  if (choice === "Open") {
    if (TEXT_EXTENSIONS.has(ext)) await vscode.window.showTextDocument(uri);
    else await vscode.env.openExternal(uri);
  } else if (choice === "Show in Folder") {
    await vscode.commands.executeCommand("revealFileInOS", uri);
  }
}

async function convertTo(document, format, file) {
  const source = sourceOf(document);
  const args = [...source.args, "-t", format.to, "-o", file];
  if (format.standalone) args.push("-s");
  if (format.to === "pdf") args.push("--pdf-engine=embedded");
  const result = await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Window, title: `Weavon is writing ${path.basename(file)}` },
    () => runWeavon(args, source),
  );
  if (result.code !== 0) throw failure(result);
  await announce(file);
}

function activeDocument() {
  const document = vscode.window.activeTextEditor?.document;
  if (!document) throw new Error("Open a document first.");
  return document;
}

/** Wraps a command so that each error shows as one error message. */
function command(run) {
  return async (...args) => {
    try {
      await run(...args);
    } catch (error) {
      vscode.window.showErrorMessage(error.message);
    }
  };
}

function activate(context) {
  const collection = vscode.languages.createDiagnosticCollection("weavon");
  context.subscriptions.push(collection);

  context.subscriptions.push(
    vscode.commands.registerCommand(
      "weavon.convert",
      command(async () => {
        const document = activeDocument();
        const format = await vscode.window.showQuickPick(OUTPUT_FORMATS, { placeHolder: "Pick the output format" });
        if (!format) return;
        const file = await outputFile(document, format.ext);
        if (file) await convertTo(document, format, file);
      }),
    ),
    vscode.commands.registerCommand(
      "weavon.exportPdf",
      command(async () => {
        const document = activeDocument();
        const file = await outputFile(document, "pdf", "", false);
        if (file) await convertTo(document, OUTPUT_FORMATS.find((f) => f.to === "pdf"), file);
      }),
    ),
    vscode.commands.registerCommand(
      "weavon.lint",
      command(async () => {
        const document = activeDocument();
        await lintDocument(document, collection);
        const count = collection.get(document.uri)?.length ?? 0;
        if (count === 0) vscode.window.showInformationMessage("Weavon found no problems.");
        else await vscode.commands.executeCommand("workbench.actions.view.problems");
      }),
    ),
    vscode.commands.registerCommand(
      "weavon.format",
      command(async () => {
        const editor = vscode.window.activeTextEditor;
        if (!editor || editor.document.languageId !== "markdown") throw new Error("Open a Markdown document first.");
        const version = editor.document.version;
        const edits = await formatEdits(editor.document);
        if (
          edits.length === 0 ||
          editor.document.isClosed ||
          (version !== undefined && editor.document.version !== version)
        ) {
          return;
        }
        const change = new vscode.WorkspaceEdit();
        change.set(editor.document.uri, edits);
        await vscode.workspace.applyEdit(change);
      }),
    ),
    vscode.commands.registerCommand(
      "weavon.diff",
      command(async () => {
        const document = activeDocument();
        const picked = await vscode.window.showOpenDialog({
          canSelectMany: false,
          openLabel: "Compare",
          title: "Pick the older version of the document",
          defaultUri: document.isUntitled ? undefined : vscode.Uri.file(path.dirname(document.uri.fsPath)),
        });
        if (!picked?.length) return;
        const format = await vscode.window.showQuickPick(DIFF_FORMATS, { placeHolder: "Pick the redline format" });
        if (!format) return;
        const file = await outputFile(document, format.ext, ".diff");
        if (!file) return;
        // -f would set the format of both files, so the new text uses --from-new.
        const source = sourceOf(document);
        const newArgs = source.args[0] === "-f" ? ["--from-new", ...source.args.slice(1)] : source.args;
        const args = ["diff", picked[0].fsPath, ...newArgs, "-t", format.to, "-o", file];
        if (format.standalone) args.push("-s");
        const result = await runWeavon(args, source);
        if (result.code !== 0) throw failure(result);
        await announce(file);
      }),
    ),
    vscode.languages.registerDocumentFormattingEditProvider(
      { language: "markdown" },
      {
        async provideDocumentFormattingEdits(document) {
          try {
            return await formatEdits(document);
          } catch (error) {
            vscode.window.showErrorMessage(error.message);
            return [];
          }
        },
      },
    ),
    vscode.workspace.onDidSaveTextDocument((document) => {
      const enabled = vscode.workspace.getConfiguration("weavon", document.uri).get("lintOnSave");
      if (!enabled || !(document.languageId in INPUT_FORMATS)) return;
      lintDocument(document, collection).catch((error) => {
        collection.delete(document.uri);
        console.error(`weavon lint failed for ${document.uri.fsPath}. ${error.message}`);
      });
    }),
    vscode.workspace.onDidCloseTextDocument((document) => {
      markDocumentClosed(document);
      collection.delete(document.uri);
    }),
  );
}

function deactivate() {}

module.exports = {
  activate,
  deactivate,
  toDiagnostics,
  sourceOf,
  runWeavon,
  lintDocument,
  formatEdits,
  markDocumentClosed,
  OUTPUT_FORMATS,
  DIFF_FORMATS,
};
