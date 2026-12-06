// Type declarations for the Weavon AST subpath (`weavon/ast` / `ast.mjs`).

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
