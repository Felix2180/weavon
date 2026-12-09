# 0003. Stability of structured output

Status. Proposed. Recorded on 2026-12-09. The owner makes it accepted, because each rule in it is a promise to the programs that read Weavon output.

## Context

Programs read the structured output of Weavon. Examples are the JSON output of the commands, the chunks and the `bbox` values of [0002](0002-locators.md), and the results of the `weavon mcp` tools. A program that reads this output breaks when a field changes its meaning, or when the program must guess the coordinate system of a box.

## Decision

### Scope

1. A Weavon structured output is a JSON or JSON Lines output whose schema Weavon defines. These outputs are not Weavon structured outputs, and they get none of the fields of this record:
   - Pandoc JSON (`-t json`, the JSON that `--filter` sends and receives, and the Lua API), because compat mode must give the same bytes as Pandoc
   - SARIF output, because SARIF has its own `version` field
   - the input schema of an MCP tool, because it describes the input. The fields go into the result of the tool.

### Version

2. Each structured output has the field `schema_version`. The value is a JSON string `"MAJOR.MINOR"`. The first value is `"1.0"`.
3. A minor version only adds fields. A change that removes a field, renames a field, or changes the meaning of a field needs a new major version.
4. In JSON Lines output, each line holds `schema_version`.
5. Version `"1.0"` of the chunk schema starts with the field names of [0002](0002-locators.md). These names replace the current names of `weavon chunk`: `text` replaces `markdown`, `tokens` replaces `token_estimate`, and `id` replaces `index`. The release notes of that release name each change.

### Boxes

6. An output that holds a box has the field `coord_origin`. An output with no box has no `coord_origin`. In JSON Lines output, each line with a box holds `coord_origin`.
7. `coord_origin` has two values, `"top-left"` and `"bottom-left"`. Weavon prints `"top-left"`.
8. A `bbox` is the array `[x0, y0, x1, y1]` in points (1/72 inch). The coordinates are on the crop box of the page, after the page rotation (`/Rotate`). So the box fits the page as a viewer shows it.

### Pages and blocks

9. The field `original_page` holds the page number in the original file. It stays correct when the user selects pages with `--pages`. For example, with `--pages 5-7`, the first page of the output has `original_page` 5.
10. A block number `bM` of [0002](0002-locators.md) is stable only for one version of the page segmentation of Weavon. A release that segments pages differently can give a block a different number.

## Reasons

- Pandoc JSON has its own version field (`pandoc-api-version`). A new field would change the bytes that compat mode must keep.
- `schema_version` lets a program refuse an output that it cannot read, before it reads a wrong value.
- A JSON number loses the minor version. `1.10` as a number reads as `1.1`. A string keeps it.
- A later minor version only adds fields. So a program that reads one minor version can read each later minor version of the same major version.
- A program that reads one line of JSON Lines, for example after `head` or `grep`, still sees the version.
- The chunk names of today do not match the locator grammar. Version `"1.0"` is the one point where the names can change, because no program reads version `"1.0"` yet.
- PDF puts the origin of the page at the bottom left. Image tools, hOCR and most extraction tools put it at the top left. `coord_origin` makes the system of each box explicit, so no program must guess. A field on an output with no box would carry no information.
- The current JSON of Weavon writes multi-word values in kebab-case, for example the codes of `weavon audit` (`"metadata-dropped"`). `"top-left"` follows that form.
- Points, the crop box and the rotation are the three facts that a program needs to draw a box on the page that a viewer shows.
- A page number that starts again at 1 after `--pages` would point at a different page of the original file.

## Rejected options

- **No version field, and the Weavon release as the version.** Many releases do not change a schema, and a program cannot read the release from the output.
- **`schema_version` as a JSON number.** As a number, the version after `1.9` would lose its last zero, so `1.10` would read as `1.1`.
- **The fields in Pandoc JSON.** Compat output would differ from Pandoc.
- **One header line for JSON Lines.** A program that reads only some lines would not see the version.
- **`coord_origin` on each output.** An output with no box would carry a field with no meaning.
- **A fixed coordinate origin that only the documents give.** A program that reads only the output cannot see the rule.
- **`"top_left"` with an underscore.** The current values of Weavon JSON use hyphens. The owner can choose the underscore form, and then the `audit` codes need the same form.
- **Removal of a field in a minor version.** A program that reads the field would break with no warning.
- **Page numbers counted from the first selected page.** They do not name the page in the original file.

## Later records

A later record decides how an index stores the segmentation version and when it rebuilds.
