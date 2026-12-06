// Tests of the extension against the real weavon program, with a small stub of
// the vscode module. Set WEAVON_BIN to the program.
//
//   WEAVON_BIN=target/debug/weavon node --test plugins/vscode/test/
"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const Module = require("node:module");

class Range {
  constructor(startLine, startCol, endLine, endCol) {
    this.start = { line: startLine, character: startCol };
    this.end = { line: endLine, character: endCol };
  }
}
class Diagnostic {
  constructor(range, message, severity) {
    Object.assign(this, { range, message, severity });
  }
}
const stub = {
  Range,
  Diagnostic,
  DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
  TextEdit: {
    replace: (range, newText) => ({ range, newText }),
  },
  workspace: {
    workspaceFolders: undefined,
    getConfiguration: () => ({ get: (key) => (key === "binaryPath" ? process.env.WEAVON_BIN : undefined) }),
  },
};
const resolve = Module._resolveFilename;
Module._resolveFilename = function (request, ...rest) {
  return request === "vscode" ? "vscode" : resolve.call(this, request, ...rest);
};
require.cache.vscode = { id: "vscode", filename: "vscode", loaded: true, exports: stub };

const extension = require("../extension.js");
const skip = process.env.WEAVON_BIN ? false : "WEAVON_BIN is not set";

function document(file, text, { dirty = false, version = 1, closed = false } = {}) {
  const doc = {
    uri: { fsPath: file, toString: () => `file://${file}` },
    languageId: "markdown",
    isUntitled: false,
    isDirty: dirty,
    version,
    isClosed: closed,
    _text: text,
    getText() {
      return this._text;
    },
    positionAt(offset) {
      return { line: 0, character: offset };
    },
  };
  return doc;
}

test("toDiagnostics maps the 1-based lint locations to 0-based ranges", () => {
  const [diagnostic] = extension.toDiagnostics([
    {
      code: "W001",
      severity: "warning",
      message: "heading level skips",
      help: "use H2 here",
      location: { start_line: 3, start_col: 5, end_line: 3, end_col: 6 },
    },
  ]);
  assert.deepEqual(diagnostic.range.start, { line: 2, character: 4 });
  assert.deepEqual(diagnostic.range.end, { line: 2, character: 5 });
  assert.equal(diagnostic.code, "W001");
  assert.equal(diagnostic.source, "weavon");
  assert.equal(diagnostic.severity, stub.DiagnosticSeverity.Warning);
  assert.equal(diagnostic.message, "heading level skips\nuse H2 here");
});

test("sourceOf reads a saved file by path and an unsaved file from standard input", () => {
  const saved = extension.sourceOf(document("/docs/a.md", "# A"));
  assert.deepEqual(saved.args, ["/docs/a.md"]);
  assert.equal(saved.input, undefined);
  const dirty = extension.sourceOf(document("/docs/a.md", "# B", { dirty: true }));
  assert.deepEqual(dirty.args, ["-f", "markdown", "-"]);
  assert.equal(dirty.input, "# B");
  assert.equal(dirty.cwd, "/docs");
});

test("runWeavon passes a file name with shell characters as one argument", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "weavon-vscode-"));
  try {
    const file = path.join(dir, "a $(touch pwned); b.md");
    fs.writeFileSync(file, "# Title\n\n### Skip\n");
    const result = await extension.runWeavon(["lint", "--diagnostics=json", "--fail-on", "never", file], { cwd: dir });
    assert.equal(result.code, 0);
    const findings = JSON.parse(result.stdout);
    assert.equal(findings[0].code, "W001");
    const [diagnostic] = extension.toDiagnostics(findings);
    assert.deepEqual(diagnostic.range.start, { line: 2, character: 0 });
    assert.equal(fs.existsSync(path.join(dir, "pwned")), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("runWeavon formats Markdown from standard input", { skip }, async () => {
  const result = await extension.runWeavon(["fmt", "-"], { input: "#   Hi\n*  a\n" });
  assert.equal(result.code, 0);
  assert.equal(result.stdout, "# Hi\n\n- a\n");
});

test("runWeavon writes a redline of unsaved text with --from-new", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "weavon-vscode-"));
  try {
    fs.writeFileSync(path.join(dir, "old.md"), "# A\n\nold text\n");
    const out = path.join(dir, "a.diff.html");
    const result = await extension.runWeavon(
      ["diff", path.join(dir, "old.md"), "--from-new", "markdown", "-", "-t", "html", "-o", out, "-s"],
      { cwd: dir, input: "# A\n\nnew text\n" },
    );
    assert.equal(result.code, 0, result.stderr);
    const html = fs.readFileSync(out, "utf8");
    assert.match(html, /<del[^>]*>old<\/del>/);
    assert.match(html, /<ins[^>]*>new<\/ins>/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("runWeavon rejects with a clear message when the program is missing", async () => {
  const saved = process.env.WEAVON_BIN;
  process.env.WEAVON_BIN = "/no/such/weavon";
  try {
    await assert.rejects(extension.runWeavon(["--version"]), /could not start \/no\/such\/weavon/);
  } finally {
    process.env.WEAVON_BIN = saved;
  }
});

test("package.json restricts weavon.binaryPath to machine scope and ships LICENSE", () => {
  const pkgPath = path.join(__dirname, "..", "package.json");
  const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
  assert.equal(pkg.contributes.configuration.properties["weavon.binaryPath"].scope, "machine");
  const licensePath = path.join(__dirname, "..", "LICENSE");
  const license = fs.readFileSync(licensePath, "utf8");
  assert.match(license, /MIT License/);
  assert.match(license, /Apache License/);
});

test("formatEdits discards stale edits when the document changes while weavon fmt runs", async () => {
  const doc = document("/docs/live.md", "#   Hi\n", { version: 1 });
  let finishFmt;
  const runner = () =>
    new Promise((resolve) => {
      finishFmt = () => resolve({ code: 0, stdout: "# Hi\n", stderr: "" });
    });

  const pending = extension.formatEdits(doc, runner);
  // Simulate the user typing while formatting is in flight.
  doc._text = "#   Hi there\n";
  doc.version = 2;
  finishFmt();

  const edits = await pending;
  assert.deepEqual(edits, []);

  // When the document does not change, the replacement edit is returned.
  const stableEdits = await extension.formatEdits(doc, async () => ({
    code: 0,
    stdout: "# Hi there\n",
    stderr: "",
  }));
  assert.equal(stableEdits.length, 1);
  assert.equal(stableEdits[0].newText, "# Hi there\n");
});

test("lintDocument ignores out-of-order completions and completions after document close", async () => {
  const entries = new Map();
  const collection = {
    set(uri, diags) {
      entries.set(uri.toString(), diags);
    },
    delete(uri) {
      entries.delete(uri.toString());
    },
    get(uri) {
      return entries.get(uri.toString());
    },
  };

  const doc = document("/docs/race.md", "# A\n", { version: 1 });
  let resolveFirst;
  let resolveSecond;
  const firstRun = extension.lintDocument(
    doc,
    collection,
    () =>
      new Promise((resolve) => {
        resolveFirst = () =>
          resolve({
            code: 0,
            stdout: JSON.stringify([{ code: "W001", severity: "warning", message: "stale finding" }]),
            stderr: "",
          });
      }),
  );
  doc.version = 2;
  const secondRun = extension.lintDocument(
    doc,
    collection,
    () =>
      new Promise((resolve) => {
        resolveSecond = () =>
          resolve({
            code: 0,
            stdout: JSON.stringify([{ code: "W005", severity: "warning", message: "fresh finding" }]),
            stderr: "",
          });
      }),
  );

  // Newer run finishes first, older run finishes second.
  resolveSecond();
  assert.equal(await secondRun, true);
  resolveFirst();
  assert.equal(await firstRun, false);

  const afterRace = collection.get(doc.uri);
  assert.equal(afterRace.length, 1);
  assert.equal(afterRace[0].code, "W005");

  // Lint completing after the document is closed must not repopulate diagnostics.
  let resolveAfterClose;
  const closeRun = extension.lintDocument(
    doc,
    collection,
    () =>
      new Promise((resolve) => {
        resolveAfterClose = () =>
          resolve({
            code: 0,
            stdout: JSON.stringify([{ code: "W001", severity: "warning", message: "ghost finding" }]),
            stderr: "",
          });
      }),
  );
  doc.isClosed = true;
  extension.markDocumentClosed(doc);
  collection.delete(doc.uri);
  resolveAfterClose();
  assert.equal(await closeRun, false);
  assert.equal(collection.get(doc.uri), undefined);
});
