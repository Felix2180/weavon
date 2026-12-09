### CLI and packaging

- On Windows, give a plain `C:\...` path, without the `\\?\` prefix, from
  `pandoc.system.with_temporary_directory`. Before, a Lua filter that joined
  that folder with `/a.txt` got "Invalid argument".
- On Windows, report a file name that Windows refuses, such as a URL with a
  space, as `invalid argument (Invalid argument)`, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> on Windows
  does.
- In a debug build, the LaTeX reader uses less stack for each level of a
  declaration such as `\scshape` or `\bf`. Before, nested `\scshape` inside
  the default nesting limit overflowed, in a Windows debug build, the thread
  size that the documentation of `Limits` names as safe.
- On Windows, `--sandbox` refuses a write to a new file with a device name,
  such as `out\NUL` or `out\CON.txt`, inside a permitted folder.
