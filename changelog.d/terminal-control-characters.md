### Security

- A warning or an error on standard error shows each control character as
  one visible character, so that a file name or a text from a document or a
  `weavon.yaml` cannot control the terminal. A line break and a tab stay.
- In native mode with `--sandbox`, `io.stderr:write` of a Lua script also
  shows each control character as one visible character.
- The JSON and SARIF loss reports, the JSON output of `weavon lint`, the
  JSON Lines chunks and the citation lock file write DEL and each C1 control
  character as a `\u` escape, as they did for the other control characters.
- The text loss report and the text output of `weavon inspect`,
  `weavon doctor`, and `weavon trust` show each control character of a file
  name as one visible character.

### Added

- `weavon::render_terminal` and `LossReport::render_terminal` give the text
  form as a `TerminalText`, which holds no control character other than its
  color codes.
