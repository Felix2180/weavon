# 0003. Stability of structured output

Status. Accepted. Recorded on 2026-12-09.

## Context

Programs read the structured output of Weavon. Examples are the JSON output of the commands, the `bbox` values of [0002](0002-locators.md), and the tool schemas of `weavon mcp`. A program that reads this output breaks when a field changes its meaning, or when the program must guess the coordinate system of a box.

## Decision

1. Each structured output has the field `schema_version`. The value names the major version and the minor version of the schema of that output.
2. Each structured output has the field `coord_origin`. It names the corner of the page where the coordinates of each box start.
3. A minor version only adds fields. A change that removes a field, renames a field, or changes the meaning of a field needs a new major version.
4. The field `original_page` holds the page number in the original file. It stays correct when the user selects pages with `--pages`. For example, with `--pages 5-7`, the first page of the output has `original_page` 5.
5. These rules apply to the JSON output of each command, to each `bbox` value, and to each MCP tool schema.

## Reasons

- `schema_version` lets a program refuse an output that it cannot read, before it reads a wrong value.
- PDF puts the origin of the page at the bottom left. Many image and layout tools put it at the top left. `coord_origin` makes the system of each box explicit, so no program must guess.
- A program that reads one minor version can read each later minor version of the same major version, because a later minor version only adds fields.
- A page number that starts again at 1 after `--pages` would point at a different page of the original file.

## Rejected options

- **No version field, and the Weavon release as the version.** Many releases do not change a schema, and a program cannot read the release from the output.
- **A fixed coordinate origin that only the documents give.** A program that reads only the output cannot see the rule.
- **Removal of a field in a minor version.** A program that reads the field would break with no warning.
- **Page numbers counted from the first selected page.** They do not name the page in the original file.

## Not decided

This record does not choose the value of `coord_origin` for each output, or the text form of `schema_version`.
