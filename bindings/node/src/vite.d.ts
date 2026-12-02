import type { BinaryInput, ConvertOptions } from "../core.js";
import type { MetaValue } from "../index.js";

/** A plain JSON value of the document metadata. */
export type MetaJson = string | boolean | MetaJson[] | { [key: string]: MetaJson };

/** The exports of each document module. */
export interface WeavonDocumentModule {
  /** The HTML body of the document. */
  html: string;
  /** The metadata, for example the YAML front matter, as plain JSON. */
  meta: Record<string, MetaJson>;
  /** The source text of the document. */
  source: string;
}

export interface WeavonPluginOptions {
  /**
   * The input format of each lower case file extension. It replaces the
   * default map, which is `.md` and `.markdown` as Markdown and `.html` as HTML.
   */
  formats?: Record<string, string>;
  /** The path, the URL or the bytes of `weavon_wasm.wasm`. The default checks `WEAVON_WASM_PATH`, then the packaged module. */
  wasm?: string | URL | BinaryInput | WebAssembly.Module;
  /** The writer options of the HTML output, for example `{ math: "svg" }`. */
  render?: Omit<ConvertOptions, "input" | "inputBase64" | "from" | "to">;
}

/** The plugin object. It works in Vite and in Rollup. */
export interface WeavonPlugin {
  name: "weavon";
  enforce: "pre";
  transform(
    this: { getModuleInfo?(id: string): { isEntry?: boolean } | null } | void,
    code: string,
    id: string,
  ): Promise<{ code: string; map: { mappings: "" } } | null>;
}

/** The input format of each default extension. */
export declare const DEFAULT_FORMATS: Readonly<Record<string, string>>;
/** Turns a Pandoc metadata value into plain JSON. Text values become strings. */
export declare function metaToJson(value: MetaValue): MetaJson;
/** Makes the plugin that turns documents into ES modules. */
export declare function weavonPlugin(options?: WeavonPluginOptions): WeavonPlugin;
export default weavonPlugin;
