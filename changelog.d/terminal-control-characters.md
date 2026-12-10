### Security

- A warning or an error on standard error shows each control character as
  one visible character, so that a file name or a text from a document or a
  `weavon.yaml` cannot control the terminal. A line break and a tab stay.
- In native mode with `--sandbox`, `io.stderr:write` of a Lua script also
  shows each control character as one visible character.
- The JSON and SARIF loss reports, the JSON output of `weavon lint`, the
  JSON Lines chunks and the citation lock file write DEL and each C1 control
  character as a `\u` escape, as they did for the other control characters.
