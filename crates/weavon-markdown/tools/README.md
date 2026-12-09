# Markdown replay tools

`html_closer_matrix.py` records the HTML closer matrix with the oracle. It
writes the replay file that the test `html_closer_replay_matches_the_oracle`
reads.

Set `WEAVON_ORACLE_PANDOC`, then run the tool.

```sh
python3 crates/weavon-markdown/tools/html_closer_matrix.py tests/html_closer_replay.json
```

Add `--containers all` to record every HTML container. Add `--batch-size N`
to set the size of each oracle batch, from 1 to 2000.
