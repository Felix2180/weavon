# Weavon for Node.js

This package converts, compares, chunks and checks documents in the JavaScript process. It also runs Pandoc AST filters that you write in JavaScript.

The package uses the Weavon WebAssembly module (`weavon_wasm.wasm`). It starts no subprocess and has no npm dependency. It replaces `node-pandoc` and JSON filters that run as separate processes. It needs Node.js 22 or later. `createWeavon` also runs in browsers, Deno and Bun.

## Install and load

Install the package from npm. The published package includes `weavon_wasm.wasm`.

```sh
npm install weavon
```

Load it in Node.js with no arguments. `loadWeavon()` loads the packaged `weavon_wasm.wasm` automatically. Pass a path or `file:` URL, or set `WEAVON_WASM_PATH`, if you want to load a custom build.

```js
import { loadWeavon } from "weavon";

const weavon = await loadWeavon();
```

In a browser, pass the `.wasm` bytes or a `Response` to `createWeavon`.

```js
import { createWeavon } from "weavon";

const weavon = await createWeavon(fetch("/weavon_wasm.wasm"));
```

## Convert

```js
const html = weavon.convert({ input: "# Hello\n\n$x^2$", from: "markdown", to: "html", math: "svg" });
const pdf = weavon.convertBytes({ input: "# Report", to: "pdf" });
weavon.sniffFormat(bytes); // for example "html", or null
```

`compat: "pandoc-3.14"` gives output that is byte-identical to Pandoc 3.14. `"pandoc-3.13"` is an alias of `"pandoc-3.14"`, so older code keeps working.

## Compare, chunk and check

```js
weavon.diff({ old: "The old text.", new: "The new text." });     // CriticMarkup text
weavon.diff({ old, new: changed, to: "pdf" });                    // Uint8Array
weavon.chunk({ input: text, maxTokens: 512 });                    // chunks with heading_path
weavon.lint({ input: text, format: "sarif" });                    // a SARIF 2.1.0 log
```

## In-process filters

`parse` reads a document into the Pandoc JSON AST. `walk` applies your visitors to the nodes. `render` writes the result. All three steps run in process.

```js
import { loadWeavon, walk, header, strong, stringify } from "weavon";

const weavon = await loadWeavon();
const doc = weavon.parse("# Hello\n\nVisit *world*.", { from: "markdown" });

const filtered = walk(doc, {
  block(node) {
    if (node.t === "Header") return header(node.c[0] + 1, node.c[2], node.c[1]);
  },
  inline(node) {
    if (node.t === "Emph") return strong(node.c);
  },
});

weavon.render(filtered, { to: "html" });
weavon.render(filtered, { to: "markdown" });
stringify(filtered); // "Hello\nVisit world."
```

`transform` does the three steps in one call. `filter` is one visitors object or an array of visitors objects that run in order.

```js
const shiftHeaders = { block: (node) => (node.t === "Header" ? header(node.c[0] + 1, node.c[2], node.c[1]) : undefined) };
const removeNotes = { inline: (node) => (node.t === "Note" ? [] : undefined) };

weavon.transform("# Hello", { from: "markdown", to: "html", filter: [shiftHeaders, removeNotes] });
```

A visitor returns one of these values.

- `undefined` keeps the node.
- A node replaces the node.
- An array of nodes puts the nodes in the place of the node. An empty array deletes the node.

The walk is bottom-up. A visitor gets a node with filtered children. The walk reaches nodes in metadata, notes, citations, table cells, captions, figures, lists and quotes. The `meta` visitor gets the metadata object and can return a new object. The walk works on a copy, so it does not change the input document.

The package has a builder for each common node, for example `str`, `emph`, `link`, `para`, `header`, `codeBlock`, `div`, `bulletList` and `table`. `index.d.ts` gives the TypeScript types of the full AST.

The `weavon/ast` export gives the AST types, the builders, `walk`, and `stringify` without the conversion API. Use it in code that only builds or changes documents.

```js
import { walk, para, str } from "weavon/ast";
```

## Cancellation

Pass a `CancelToken` as `cancelToken`, and call `cancel()` to stop the conversion. Both backends throw a `WeavonError` with the code `ResultCode.CANCELLED`. With the Node-API addon, Weavon checks the token during the conversion. The WebAssembly backend checks the token before and after the conversion.

```js
import { CancelToken, convertAsync } from "weavon";

const token = new CancelToken();
setTimeout(() => token.cancel(), 2000);
const html = await convertAsync(text, { from: "markdown", to: "html", cancelToken: token });
```

## Vite and Rollup

The `weavon/vite` plugin turns each imported Markdown or HTML file into an ES module. The module exports `html`, `meta` with the front matter as plain JSON, and `source` with the text of the file.

```js
// vite.config.js
import { weavonPlugin } from "weavon/vite";

export default { plugins: [weavonPlugin()] };
```

```js
import { html, meta } from "./posts/first.md";
```

The plugin loads the packaged `weavon_wasm.wasm` automatically, or uses `WEAVON_WASM_PATH` or the `wasm` option when set. The `formats` option maps other extensions to input formats, for example `{ ".txt": "markdown" }`. The `render` option holds writer options for the HTML, for example `{ math: "svg" }`. An HTML page that is an entry point of the build stays a page, and an import with a Vite query such as `?raw` stays as Vite makes it. The same plugin object works in Rollup.

## Errors

Each method throws a `WeavonError` on failure. The `code` property holds one of the `ResultCode` values.

| Code | Value | Cause |
|---|---|---|
| `INVALID_ARG` | 1 | An argument is not valid. |
| `CONVERT` | 2 | The conversion failed. An unknown format is an example. |
| `PANIC` | 3 | Weavon stopped on an internal error. |
| `UTF8` | 4 | A text input is not valid UTF-8. |
| `CANCELLED` | 5 | The conversion was cancelled through its `CancelToken`. |
| `TIMEOUT` | 6 | The conversion passed its time limit. |

After an internal error, the instance refuses later calls. Load a new instance.

## Run the tests

From a source checkout, build the WebAssembly module and run the test suite.

```sh
cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf
npm test
```

## License

MIT OR Apache-2.0
