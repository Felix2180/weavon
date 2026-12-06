// Type declarations for the Weavon Node.js package (`index.mjs` and `ast.mjs`).

import type {
  BinaryInput,
  ChunkOptions,
  ConvertOptions,
  DiffOptions,
  LintFinding,
  LintOptions,
  WeavonChunk,
  WeavonVersion,
  WasmSource,
} from "./core.js";

export { WeavonError, ResultCode } from "./core.js";
export type {
  BinaryInput,
  ChunkOptions,
  ConvertOptions,
  DiffOptions,
  LintFinding,
  LintLocation,
  LintOptions,
  WeavonChunk,
  WeavonVersion,
  ResultCodeValue,
  WasmSource,
} from "./core.js";

// The Pandoc JSON AST.

/** The attributes of a node, as `[identifier, classes, [[key, value], ...]]`. */
export type Attr = [identifier: string, classes: string[], attributes: Array<[string, string]>];
/** The URL and the title of a link or an image. */
export type Target = [url: string, title: string];
/** The format of raw content, for example `html` or `latex`. */
export type Format = string;

export type MathType = { t: "DisplayMath" } | { t: "InlineMath" };
export type QuoteType = { t: "SingleQuote" } | { t: "DoubleQuote" };
export type CitationMode = { t: "AuthorInText" } | { t: "SuppressAuthor" } | { t: "NormalCitation" };
export type Alignment = { t: "AlignLeft" } | { t: "AlignRight" } | { t: "AlignCenter" } | { t: "AlignDefault" };
export type ColWidth = { t: "ColWidth"; c: number } | { t: "ColWidthDefault" };
export type ListNumberStyle = {
  t: "DefaultStyle" | "Example" | "Decimal" | "LowerRoman" | "UpperRoman" | "LowerAlpha" | "UpperAlpha";
};
export type ListNumberDelim = { t: "DefaultDelim" | "Period" | "OneParen" | "TwoParens" };
export type ListAttributes = [start: number, style: ListNumberStyle, delimiter: ListNumberDelim];

export interface Citation {
  citationId: string;
  citationPrefix: Inline[];
  citationSuffix: Inline[];
  citationMode: CitationMode;
  citationNoteNum: number;
  citationHash: number;
}

export type Caption = [short: Inline[] | null, long: Block[]];
export type ColSpec = [Alignment, ColWidth];
export type Cell = [attr: Attr, alignment: Alignment, rowSpan: number, colSpan: number, content: Block[]];
export type Row = [attr: Attr, cells: Cell[]];
export type TableHead = [attr: Attr, rows: Row[]];
export type TableBody = [attr: Attr, rowHeadColumns: number, head: Row[], body: Row[]];
export type TableFoot = [attr: Attr, rows: Row[]];

export type Inline =
  | { t: "Str"; c: string }
  | { t: "Emph" | "Underline" | "Strong" | "Strikeout" | "Superscript" | "Subscript" | "SmallCaps"; c: Inline[] }
  | { t: "Quoted"; c: [QuoteType, Inline[]] }
  | { t: "Cite"; c: [Citation[], Inline[]] }
  | { t: "Code"; c: [Attr, string] }
  | { t: "Space" | "SoftBreak" | "LineBreak" }
  | { t: "Math"; c: [MathType, string] }
  | { t: "RawInline"; c: [Format, string] }
  | { t: "Link" | "Image"; c: [Attr, Inline[], Target] }
  | { t: "Note"; c: Block[] }
  | { t: "Span"; c: [Attr, Inline[]] };

export type Block =
  | { t: "Plain" | "Para"; c: Inline[] }
  | { t: "LineBlock"; c: Inline[][] }
  | { t: "CodeBlock"; c: [Attr, string] }
  | { t: "RawBlock"; c: [Format, string] }
  | { t: "BlockQuote"; c: Block[] }
  | { t: "OrderedList"; c: [ListAttributes, Block[][]] }
  | { t: "BulletList"; c: Block[][] }
  | { t: "DefinitionList"; c: Array<[Inline[], Block[][]]> }
  | { t: "Header"; c: [level: number, Attr, Inline[]] }
  | { t: "HorizontalRule" }
  | { t: "Table"; c: [Attr, Caption, ColSpec[], TableHead, TableBody[], TableFoot] }
  | { t: "Figure"; c: [Attr, Caption, Block[]] }
  | { t: "Div"; c: [Attr, Block[]] };

export type MetaValue =
  | { t: "MetaMap"; c: Record<string, MetaValue> }
  | { t: "MetaList"; c: MetaValue[] }
  | { t: "MetaBool"; c: boolean }
  | { t: "MetaString"; c: string }
  | { t: "MetaInlines"; c: Inline[] }
  | { t: "MetaBlocks"; c: Block[] };

/** A plain Pandoc JSON AST document object. */
export interface Document {
  "pandoc-api-version": number[];
  meta: Record<string, MetaValue>;
  blocks: Block[];
}

/** Alias for `Document` (the plain Pandoc JSON AST shape). */
export type AstDocument = Document;

/** Alias for `Document` (the plain Pandoc JSON AST shape). */
export type PandocDocument = Document;

/** The result of a visitor. `undefined` keeps the node. An array replaces it with 0 or more nodes. */
export type VisitResult<T> = T | T[] | null | undefined | void;

/** The visitors of `walk`. */
export interface WalkVisitors {
  block?(node: Block): VisitResult<Block>;
  inline?(node: Inline): VisitResult<Inline>;
  meta?(meta: Record<string, MetaValue>): Record<string, MetaValue> | undefined | void;
}

/** The Pandoc API version of the documents that this package makes. */
export declare const PANDOC_API_VERSION: readonly number[];

/** Applies filter visitors to each node, bottom-up, and returns a new document. */
export declare function walk(doc: Document, visitors?: WalkVisitors): Document;
/** Returns the plain text of a document, a node, a metadata value or an array of nodes. */
export declare function stringify(
  value: Document | Block | Inline | MetaValue | ReadonlyArray<Block | Inline>,
): string;
/** The deepest JSON nesting that `walk` and `stringify` accept. A deeper value gives a `WeavonError`. */
export declare const MAX_WALK_DEPTH: number;

// Builders.

export declare function attr(identifier?: string, classes?: string[], attributes?: Array<[string, string]>): Attr;
export declare function str(text: string): Inline;
export declare function space(): Inline;
export declare function softBreak(): Inline;
export declare function lineBreak(): Inline;
export declare function emph(content: Iterable<Inline>): Inline;
export declare function strong(content: Iterable<Inline>): Inline;
export declare function strikeout(content: Iterable<Inline>): Inline;
export declare function underline(content: Iterable<Inline>): Inline;
export declare function superscript(content: Iterable<Inline>): Inline;
export declare function subscript(content: Iterable<Inline>): Inline;
export declare function smallCaps(content: Iterable<Inline>): Inline;
export declare function quoted(content: Iterable<Inline>, kind?: "SingleQuote" | "DoubleQuote"): Inline;
export declare function code(text: string, attributes?: Attr): Inline;
export declare function math(text: string, display?: boolean): Inline;
export declare function rawInline(format: Format, text: string): Inline;
export declare function link(content: Iterable<Inline>, url: string, title?: string, attributes?: Attr): Inline;
export declare function image(alt: Iterable<Inline>, url: string, title?: string, attributes?: Attr): Inline;
export declare function span(content: Iterable<Inline>, attributes?: Attr): Inline;
export declare function note(blocks: Iterable<Block>): Inline;
export declare function plain(content: Iterable<Inline>): Block;
export declare function para(content: Iterable<Inline>): Block;
export declare function header(level: number, content: Iterable<Inline>, attributes?: Attr): Block;
export declare function codeBlock(text: string, attributes?: Attr): Block;
export declare function rawBlock(format: Format, text: string): Block;
export declare function blockQuote(blocks: Iterable<Block>): Block;
export declare function bulletList(items: Array<Iterable<Block>>): Block;
export declare function orderedList(
  items: Array<Iterable<Block>>,
  start?: number,
  style?: ListNumberStyle["t"],
  delimiter?: ListNumberDelim["t"],
): Block;
export declare function definitionList(entries: Array<[Iterable<Inline>, Array<Iterable<Block>>]>): Block;
export declare function horizontalRule(): Block;
export declare function div(blocks: Iterable<Block>, attributes?: Attr): Block;
export declare function figure(blocks: Iterable<Block>, caption?: Iterable<Block>, attributes?: Attr): Block;
export declare function table(head: Block[][], rows: Block[][][], caption?: Iterable<Block>, attributes?: Attr): Block;
export declare function metaString(text: string): MetaValue;
export declare function metaBool(value: boolean): MetaValue;
export declare function metaInlines(content: Iterable<Inline>): MetaValue;
export declare function metaBlocks(blocks: Iterable<Block>): MetaValue;
export declare function metaList(values: Iterable<MetaValue>): MetaValue;
export declare function metaMap(entries: Record<string, MetaValue>): MetaValue;
export declare function doc(blocks?: Iterable<Block>, meta?: Record<string, MetaValue>): Document;

// Zero-copy native N-API + seamless WASM fallback API.

/** Active backend identifier: `"native"` for the N-API addon, `"wasm"` for WebAssembly fallback. */
export type BackendKind = "native" | "wasm";

/** Returns `"native"` when the N-API addon is loaded, or `"wasm"` otherwise. */
export declare function backend(): BackendKind;

/** Progress event emitted during conversion stages. */
export interface ProgressEvent {
  stage: string;
  fileIndex?: number;
  fileTotal?: number;
  message?: string;
}

/** Cooperative cancellation token for sync and async conversions. */
export declare class CancelToken {
  constructor();
  cancel(): void;
  readonly isCancelled: boolean;
}

/** Selective-conversion AST callbacks keyed by Pandoc node type name. */
export type SelectiveWalkCallbacks = {
  [K in Block["t"]]?: (node: Extract<Block, { t: K }>) => VisitResult<Block>;
} & {
  [K in Inline["t"]]?: (node: Extract<Inline, { t: K }>) => VisitResult<Inline>;
} & {
  Block?: (node: Block) => VisitResult<Block>;
  Inline?: (node: Inline) => VisitResult<Inline>;
  block?: (node: Block) => VisitResult<Block>;
  inline?: (node: Inline) => VisitResult<Inline>;
};

export interface NativeParseOptions extends ParseOptions {
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

export interface ToFormatOptions {
  compat?: "native" | "pandoc-3.14" | "pandoc-3.13";
  standalone?: boolean;
  math?: "mathml" | "plain" | "svg";
  sourceDateEpoch?: number;
  media?: Record<string, string | BinaryInput>;
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

export interface ToPdfOptions {
  preset?: "article" | "report" | "book" | "letter" | "resume" | "slides";
  standard?: string | string[];
  css?: string;
  sourceDateEpoch?: number;
  media?: Record<string, string | BinaryInput>;
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

export interface DocChunkOptions {
  maxTokens?: number;
  overlap?: number;
  overlapTokens?: number;
  clean?: boolean;
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

export interface DocLintOptions {
  format?: "json" | "sarif" | "human";
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

export interface NativeConvertOptions extends Omit<ConvertOptions, "input" | "inputBase64"> {
  cancelToken?: CancelToken;
  progress?: (event: ProgressEvent) => void;
}

/**
 * In-memory managed Weavon document returned by `Document.parse(...)`.
 *
 * On the native backend this holds the Rust `Pandoc` AST directly (`Arc<Mutex<Option<Pandoc>>>`)
 * with zero-copy selective-conversion `walk()`. On the WASM fallback it wraps the AST transparently.
 */
export interface NativeDocument {
  toFormat(to: string, options?: ToFormatOptions): string | Buffer;
  toPdf(options?: ToPdfOptions): Buffer;
  toJson(): string;
  blockCount(): number;
  meta(): Record<string, unknown>;
  walk(callbacks: SelectiveWalkCallbacks): this;
  chunks(options?: DocChunkOptions): WeavonChunk[];
  lint(options?: DocLintOptions & { format: "human" }): string;
  lint(options?: DocLintOptions & { format: "sarif" }): Record<string, unknown>;
  lint(options?: DocLintOptions): LintFinding[];
}

/** Alias for `NativeDocument`. */
export type WeavonDocument = NativeDocument;

/** Runtime constructor/namespace for managed Weavon documents (`Document.parse(...)`). */
export interface NativeDocumentConstructor {
  readonly prototype: NativeDocument;
  new (internal: never): NativeDocument;
  parse(input: string | BinaryInput, options?: NativeParseOptions): NativeDocument;
}

/**
 * Runtime value for managed in-memory documents (`Document.parse(...)` and `x instanceof Document`).
 *
 * In TypeScript type position, `Document` preserves backward compatibility as the plain Pandoc
 * JSON AST interface (`AstDocument`); use `NativeDocument` / `WeavonDocument` to annotate
 * instances returned by `Document.parse(...)`.
 */
export declare const Document: NativeDocumentConstructor;

export declare function version(): WeavonVersion;
export declare function convert(input: string | BinaryInput, options?: NativeConvertOptions): string | Buffer;
export declare function convert(options: ConvertOptions & { cancelToken?: CancelToken; progress?: (event: ProgressEvent) => void }): string | Buffer;
export declare function convertAsync(input: string | BinaryInput, options?: NativeConvertOptions): Promise<string | Buffer>;
export declare function convertAsync(options: ConvertOptions & { cancelToken?: CancelToken; progress?: (event: ProgressEvent) => void }): Promise<string | Buffer>;
export declare function diff(
  oldInput: string | BinaryInput,
  newInput: string | BinaryInput,
  options?: Omit<DiffOptions, "old" | "new"> & { oldFormat?: string; newFormat?: string; cancelToken?: CancelToken },
): string | Buffer;
export declare function diff(options: DiffOptions & { cancelToken?: CancelToken }): string | Buffer;
export declare function chunk(
  input: string | BinaryInput,
  options?: Omit<ChunkOptions, "input"> & { overlap?: number; cancelToken?: CancelToken },
): WeavonChunk[];
export declare function chunk(options: ChunkOptions & { overlap?: number; cancelToken?: CancelToken }): WeavonChunk[];
export declare function lint(
  input: string | BinaryInput,
  options?: Omit<LintOptions, "input"> & { cancelToken?: CancelToken },
): LintFinding[] | Record<string, unknown> | string;
export declare function lint(options: LintOptions & { cancelToken?: CancelToken }): LintFinding[] | Record<string, unknown> | string;

// The client.

/** The reader options of `parse`. They are the convert options without `input` and `to`. */
export type ParseOptions = Omit<ConvertOptions, "input" | "inputBase64" | "to">;
/** The writer options of `render`. They are the convert options without the input fields. */
export type RenderOptions = Omit<ConvertOptions, "input" | "inputBase64" | "from">;
/**
 * The options of `transform`. `from`, `mainContent`, `clean` and `baseUrl`
 * go to `parse`. `compat` goes to `parse` and `render`. The other options
 * go to `render`.
 */
export interface TransformOptions extends RenderOptions {
  /** The input format. The default finds it from the input. */
  from?: string;
  /** The visitors, or an array of visitors that run in order. */
  filter?: WalkVisitors | WalkVisitors[];
}

/**
 * One loaded Weavon module. Each method runs in the process in a sandbox,
 * with no subprocess, and throws a `WeavonError` on failure.
 */
export declare class WeavonClient {
  private constructor();
  version(): WeavonVersion;
  sniffFormat(input: string | BinaryInput): string | null;
  convert(options: ConvertOptions): string;
  convertBytes(options: ConvertOptions): Uint8Array;
  diff(options: DiffOptions & { to: "pdf" | "docx" }): Uint8Array;
  diff(options: DiffOptions): string;
  chunk(options: ChunkOptions): WeavonChunk[];
  lint(options: LintOptions & { format: "human" }): string;
  lint(options: LintOptions & { format: "sarif" }): Record<string, unknown>;
  lint(options: LintOptions): LintFinding[];
  /** Reads a document into the Pandoc JSON AST. */
  parse(input: string | BinaryInput, options?: ParseOptions): Document;
  /** Writes a document and returns the output text. */
  render(doc: Document, options: RenderOptions): string;
  /** Writes a document and returns the output bytes, for example PDF. */
  renderBytes(doc: Document, options: RenderOptions): Uint8Array;
  /** Reads a document, applies the filter and writes the result. */
  transform(input: string | BinaryInput, options: TransformOptions): string;
}

/** Loads the module from bytes, a `WebAssembly.Module` or a `Response`. */
export declare function createWeavon(source: WasmSource): Promise<WeavonClient>;
/** Loads the module from a path, a `file:` URL, any `createWeavon` source, or `WEAVON_WASM_PATH`. */
export declare function loadWeavon(source?: string | URL | WasmSource): Promise<WeavonClient>;
