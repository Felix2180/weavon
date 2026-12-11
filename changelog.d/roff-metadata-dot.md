### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- In the man and ms writers, a leading `.` of a metadata value gets `\&`
  only where the value starts an output line. This also applies to a value
  from `-M`. The man title keeps its `\&` in the `.TH` line.
- In the man and ms writers, a line break, a tab, or a run of spaces in a
  metadata string gives one space. This applies to each metadata string
  other than the title, for example a value from `-M`. Each line of the
  title that starts with `.` gets `\&`.
