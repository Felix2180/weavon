### Security

- In a project with a trusted `weavon.yaml`, a program in the project folder
  starts only when `weavon trust` recorded it. This includes the interpreter
  of a filter, the PDF engine of the output format, and the LaTeX engines of
  `pdf-fallback: fragment`. `weavon trust` prints each such program.
- In a project with a trusted `weavon.yaml`, a folder of the `PATH` with a
  relative path never gives a program.
- A remote fetch starts `curl` only from a folder of the `PATH` with an
  absolute path.
- Before each start of a trusted program, Weavon checks who can change the
  program first, and then its hash.
- On Windows, the check of a trusted program reads the owner and the access
  control list of a symbolic link or a junction itself, follows each link of
  a chain, and fails for an entry with no access control list. No other
  account can add a file to the folder that holds the program.
- On Linux, the check of a trusted program reads the NFSv4 access control
  list, and fails for a program on an SMB or CIFS network share.
- On Linux, a line of `/etc/nsswitch.conf` that ends with a backslash makes
  the check of a trusted program treat the accounts as remote. The source
  `compat` and a source other than local files for `initgroups`,
  `passwd_compat`, or `group_compat` also count as remote.
- On macOS, the check of a trusted program fails for a program on a volume
  that is not local, for example an SMB, NFS, or WebDAV mount.
- In a project with a trusted `weavon.yaml`, `pandoc.pipe` and
  `pandoc.system.command` of a trusted Lua script follow the same rule for
  the programs that they start. `os.execute` and `io.popen` give a shell
  command to `/bin/sh -c`, or to `cmd.exe /c` on Windows, so Weavon cannot
  check the program that the shell starts.
- Weavon reads a WebAssembly filter one time, and checks the hash of those
  bytes before the interpreter runs them.

### Fixed

- A filter, a custom reader or writer, or a PDF engine that only the command
  line names runs after `weavon trust` as in a folder with no trusted
  `weavon.yaml`. For example, `weavon --filter ./mine.sh doc.md` runs
  `./mine.sh`.
- On macOS, an access control list entry that only the children of a folder
  inherit no longer makes `weavon trust` refuse the folder.
- On Linux, an action in brackets in `/etc/nsswitch.conf`, such as
  `[NOTFOUND=return]`, and the source `usrfiles` no longer hide your private
  group from the check of a trusted program.
