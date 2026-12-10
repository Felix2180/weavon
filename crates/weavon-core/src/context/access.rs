//! The owner of an entry of a path, the other principals that can change
//! the entry, and the accounts of the system. The rule for a trusted
//! program of `weavon trust` reads these facts.

use weavon_ast::Text;

use super::PathKind;

/// The facts of one entry of a path. A query does not follow a final
/// symbolic link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryAccess {
    /// An entry on a Unix system.
    Unix(UnixEntry),
    /// An entry on Windows.
    Windows(WindowsEntry),
}

/// One entry of a path on a Unix system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixEntry {
    /// The kind of the entry.
    pub kind: PathKind,
    /// The user ID of the owner.
    pub uid: u32,
    /// The name of the owner, or the user ID when the system has no name.
    pub owner_name: Text,
    /// The group ID of the entry.
    pub gid: u32,
    /// The name of the group, or the group ID when the system has no name.
    pub group_name: Text,
    /// The permission bits with the sticky bit, for example `0o1777`.
    pub mode: u32,
    /// `true` on a volume that shows each entry as owned by the user who
    /// looks at it (the macOS mount option `noowners`).
    pub ignores_owners: bool,
    /// Each principal that an entry of the access control list lets change
    /// the entry. A Linux entry counts only with the write bit of the mask.
    pub acl_writers: Vec<Principal>,
}

/// The principal of an entry of an access control list: a name, a decimal
/// ID or a UUID, as the system gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// A user.
    User(Text),
    /// A group.
    Group(Text),
}

/// One entry of a path on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsEntry {
    /// The kind of the entry.
    pub kind: PathKind,
    /// The owner, which Windows lets change the permissions of the entry.
    pub owner: WindowsAccount,
    /// Each allow entry of the access control list that applies to the
    /// entry itself.
    pub grants: Vec<WindowsGrant>,
}

/// A Windows account or group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsAccount {
    /// The security identifier (SID), for example `S-1-5-18`.
    pub sid: Text,
    /// The name, for example `NT AUTHORITY\SYSTEM`, or empty when the
    /// system has no name for the SID.
    pub name: Text,
}

/// An allow entry of a Windows access control list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsGrant {
    /// The account that the entry gives the rights to.
    pub account: WindowsAccount,
    /// The access mask of the rights, for example `0x10000` for delete.
    pub rights: u32,
}

/// The accounts of the system that the rule for a trusted program needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accounts {
    /// The accounts of a Unix system.
    Unix(UnixAccounts),
    /// The account of the user on Windows.
    Windows(WindowsAccounts),
}

/// The accounts of a Unix system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixAccounts {
    /// The effective user ID.
    pub uid: u32,
    /// The name of the user.
    pub name: Text,
    /// Each group whose members can become root with `sudo` in the default
    /// configuration of the system: `admin` on macOS, and `sudo`, `wheel`
    /// and `admin` on Linux.
    pub admin_groups: Vec<UnixGroup>,
    /// root and each listed member of an admin group.
    pub admins: Vec<u32>,
    /// The group that only the user has, when the system can prove it: the
    /// primary group of the user, with the name of the user, no other listed
    /// member, and no other account with it as the primary group.
    pub private_group: Option<UnixGroup>,
    /// `true` on macOS when no other login account exists and the Mac has
    /// no directory binding.
    pub sole_account: bool,
}

/// A group of a Unix system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixGroup {
    /// The group ID.
    pub gid: u32,
    /// The name, which an entry of an access control list can give in
    /// place of the ID.
    pub name: Text,
}

/// The account of the user on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsAccounts {
    /// The SID of the user.
    pub user: Text,
}

#[cfg(unix)]
pub(super) use unix::{accounts, entry_access};
#[cfg(windows)]
pub(super) use windows::{accounts, entry_access};

#[cfg(unix)]
#[expect(clippy::unnecessary_wraps, reason = "the user ID exists only on Unix")]
pub(super) fn user_id() -> std::io::Result<u32> {
    Ok(nix::unistd::geteuid().as_raw())
}

#[cfg(not(unix))]
pub(super) fn user_id() -> std::io::Result<u32> {
    Err(super::files::not_available("the user ID"))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn entry_access(paths: &[&str]) -> std::io::Result<Vec<EntryAccess>> {
    Err(super::files::not_available(
        paths.first().copied().unwrap_or("a path"),
    ))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn accounts() -> std::io::Result<Accounts> {
    Err(super::files::not_available("the accounts of the system"))
}

#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "`NativeHost` reads the facts of the file system and the accounts here"
)]
mod unix {
    use std::io;
    use std::os::unix::fs::MetadataExt;

    use super::{Accounts, EntryAccess, PathKind, Principal, UnixAccounts, UnixEntry, UnixGroup};

    pub(crate) fn entry_access(paths: &[&str]) -> io::Result<Vec<EntryAccess>> {
        paths.iter().map(|path| entry(path)).collect()
    }

    fn entry(path: &str) -> io::Result<EntryAccess> {
        let meta = std::fs::symlink_metadata(path)?;
        let file_type = meta.file_type();
        let kind = if file_type.is_symlink() {
            PathKind::SymbolicLink
        } else if file_type.is_dir() {
            PathKind::Directory
        } else {
            PathKind::File
        };
        let link = kind == PathKind::SymbolicLink;
        let owner_name = nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(meta.uid()))
            .ok()
            .flatten()
            .map_or_else(|| meta.uid().to_string(), |user| user.name);
        let group_name = nix::unistd::Group::from_gid(nix::unistd::Gid::from_raw(meta.gid()))
            .ok()
            .flatten()
            .map_or_else(|| meta.gid().to_string(), |group| group.name);
        Ok(EntryAccess::Unix(UnixEntry {
            kind,
            uid: meta.uid(),
            owner_name: owner_name.into(),
            gid: meta.gid(),
            group_name: group_name.into(),
            mode: meta.mode() & 0o7777,
            ignores_owners: ignores_owners(if link { parent(path) } else { path })?,
            acl_writers: if link { Vec::new() } else { acl_writers(path)? },
        }))
    }

    fn parent(path: &str) -> &str {
        match path.rfind('/') {
            Some(0) => "/",
            Some(end) => &path[..end],
            None => ".",
        }
    }

    #[cfg(target_os = "macos")]
    fn ignores_owners(path: &str) -> io::Result<bool> {
        let volume = nix::sys::statfs::statfs(path)?;
        Ok(volume
            .flags()
            .contains(nix::mount::MntFlags::MNT_IGNORE_OWNERSHIP))
    }

    #[cfg(not(target_os = "macos"))]
    fn ignores_owners(_path: &str) -> io::Result<bool> {
        Ok(false)
    }

    #[cfg(target_os = "macos")]
    fn acl_writers(path: &str) -> io::Result<Vec<Principal>> {
        use exacl::{AclEntryKind, AclOption, Flag, Perm};
        let change = Perm::WRITE
            | Perm::APPEND
            | Perm::DELETE
            | Perm::DELETE_CHILD
            | Perm::WRITEATTR
            | Perm::WRITEEXTATTR
            | Perm::WRITESECURITY
            | Perm::CHOWN;
        let entries = match exacl::getfacl(path, AclOption::empty()) {
            Ok(entries) => entries,
            Err(error) if no_acl_support(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        Ok(entries
            .into_iter()
            .filter(|entry| {
                entry.allow
                    && entry.perms.intersects(change)
                    && !entry.flags.contains(Flag::ONLY_INHERIT)
            })
            .map(|entry| match entry.kind {
                AclEntryKind::Group => Principal::Group(entry.name.into()),
                _ => Principal::User(entry.name.into()),
            })
            .collect())
    }

    /// Reads the access ACL of `path` from its extended attribute
    /// `system.posix_acl_access`.
    #[cfg(target_os = "linux")]
    fn acl_writers(path: &str) -> io::Result<Vec<Principal>> {
        use nix::unistd::{Gid, Group, Uid, User};
        let mut bytes = vec![0; 4 + 8 * 1024];
        let size = match rustix::fs::lgetxattr(path, "system.posix_acl_access", &mut bytes[..]) {
            Ok(size) => size,
            Err(error) if error == rustix::io::Errno::NODATA => return Ok(Vec::new()),
            Err(error) => {
                let error = io::Error::from(error);
                return if no_acl_support(&error) {
                    Ok(Vec::new())
                } else {
                    Err(error)
                };
            }
        };
        let writers = super::posix_acl_writers(&bytes[..size]).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{path} has an access control list that Weavon cannot read"),
            )
        })?;
        Ok(writers
            .into_iter()
            .map(|writer| match writer {
                super::AclId::User(id) => Principal::User(
                    User::from_uid(Uid::from_raw(id))
                        .ok()
                        .flatten()
                        .map_or_else(|| id.to_string(), |user| user.name)
                        .into(),
                ),
                super::AclId::Group(id) => Principal::Group(
                    Group::from_gid(Gid::from_raw(id))
                        .ok()
                        .flatten()
                        .map_or_else(|| id.to_string(), |group| group.name)
                        .into(),
                ),
            })
            .collect())
    }

    /// A Unix system with no ACL support in this build gives an error, so
    /// the rule refuses each program.
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn acl_writers(path: &str) -> io::Result<Vec<Principal>> {
        Err(super::super::files::not_available(path))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn no_acl_support(error: &io::Error) -> bool {
        use nix::errno::Errno;
        error.kind() == io::ErrorKind::Unsupported
            || error.raw_os_error() == Some(Errno::EOPNOTSUPP as i32)
            || error.raw_os_error() == Some(Errno::ENOTSUP as i32)
    }

    #[cfg(all(test, target_os = "macos"))]
    #[test]
    fn an_entry_that_only_children_inherit_gives_no_writer_of_the_folder() {
        let folder = std::env::temp_dir().join(format!("weavon-acl-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder is made");
        let path = folder.to_str().expect("the path is text");
        let writers = |entry: &str| {
            let chmod = std::process::Command::new("/bin/chmod")
                .args(["-N", path])
                .status()
                .and_then(|_| {
                    std::process::Command::new("/bin/chmod")
                        .args(["+a", entry, path])
                        .status()
                })
                .expect("chmod runs");
            assert!(chmod.success(), "{entry}");
            acl_writers(path).expect("the list is read")
        };
        let inherited = writers("everyone allow add_file,only_inherit,directory_inherit");
        let own = writers("everyone allow add_file");
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
        assert_eq!(inherited, Vec::new());
        assert_eq!(own, vec![Principal::Group("everyone".into())]);
    }

    pub(crate) fn accounts() -> io::Result<Accounts> {
        use nix::unistd::{Group as NixGroup, User};
        let uid = nix::unistd::geteuid();
        let user = User::from_uid(uid)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "the user has no account entry")
        })?;
        let mut admin_groups = Vec::new();
        let mut admins = vec![0];
        for name in ADMIN_GROUPS {
            let Some(group) = NixGroup::from_name(name)? else {
                continue;
            };
            for member in &group.mem {
                if let Some(account) = User::from_name(member)? {
                    admins.push(account.uid.as_raw());
                }
            }
            admin_groups.push(UnixGroup {
                gid: group.gid.as_raw(),
                name: group.name.as_str().into(),
            });
        }
        let primary = NixGroup::from_gid(user.gid)?;
        let local = local_accounts()?;
        let private_group = primary
            .filter(|group| {
                group.name == user.name
                    && group.mem.iter().all(|member| *member == user.name)
                    && local.as_ref().is_some_and(|local| {
                        local
                            .primary_groups
                            .iter()
                            .all(|(name, gid)| *gid != group.gid.as_raw() || *name == user.name)
                    })
            })
            .map(|group| UnixGroup {
                gid: group.gid.as_raw(),
                name: group.name.as_str().into(),
            });
        Ok(Accounts::Unix(UnixAccounts {
            uid: uid.as_raw(),
            name: user.name.as_str().into(),
            admin_groups,
            admins,
            private_group,
            sole_account: local.is_some_and(|local| local.sole_account(uid.as_raw())),
        }))
    }

    #[cfg(target_os = "macos")]
    const ADMIN_GROUPS: &[&str] = &["admin"];
    #[cfg(not(target_os = "macos"))]
    const ADMIN_GROUPS: &[&str] = &["sudo", "wheel", "admin"];

    /// Each account of the system, from a source that lists each one.
    struct LocalAccounts {
        /// The name and the primary group ID of each account.
        primary_groups: Vec<(String, u32)>,
        /// The name and the user ID of each account.
        users: Vec<(String, u32)>,
    }

    impl LocalAccounts {
        /// `true` when no other account can log in. macOS gives login
        /// accounts the IDs from 500, and the Guest account the ID 201.
        fn sole_account(&self, uid: u32) -> bool {
            self.users
                .iter()
                .all(|(name, id)| *id == uid || (*id < 500 && *id != 201 && name != "Guest"))
        }
    }

    /// The accounts of the local directory, or `None` when the Mac has a
    /// directory binding, so another source can give more accounts.
    #[cfg(target_os = "macos")]
    fn local_accounts() -> io::Result<Option<LocalAccounts>> {
        let search = dscl(&["/Search", "-read", "/", "CSPSearchPath"])?;
        let bound = search
            .split_whitespace()
            .skip(1)
            .any(|node| node != "/Local/Default" && node != "/BSD/local");
        if bound {
            return Ok(None);
        }
        let column = |text: &str| -> Vec<(String, u32)> {
            text.lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    let name = fields.next()?;
                    let id = fields.next()?.parse().ok()?;
                    Some((name.to_owned(), id))
                })
                .collect()
        };
        Ok(Some(LocalAccounts {
            primary_groups: column(&dscl(&[".", "-list", "/Users", "PrimaryGroupID"])?),
            users: column(&dscl(&[".", "-list", "/Users", "UniqueID"])?),
        }))
    }

    #[cfg(target_os = "macos")]
    fn dscl(arguments: &[&str]) -> io::Result<String> {
        let output = std::process::Command::new("/usr/bin/dscl")
            .args(arguments)
            .stdin(std::process::Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "dscl {} failed",
                arguments.join(" ")
            )));
        }
        String::from_utf8(output.stdout).map_err(io::Error::other)
    }

    /// The accounts of `/etc/passwd`, or `None` when the name service
    /// switch also reads accounts from a source that can have more.
    #[cfg(not(target_os = "macos"))]
    fn local_accounts() -> io::Result<Option<LocalAccounts>> {
        const LOCAL: &[&str] = &["files", "compat", "systemd", "mymachines", "altfiles"];
        match std::fs::read_to_string("/etc/nsswitch.conf") {
            Ok(text) => {
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or_default();
                    let Some((database, sources)) = line.split_once(':') else {
                        continue;
                    };
                    if !matches!(database.trim(), "passwd" | "group") {
                        continue;
                    }
                    let remote = sources
                        .split_whitespace()
                        .filter(|source| !source.starts_with('['))
                        .any(|source| !LOCAL.contains(&source));
                    if remote {
                        return Ok(None);
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let passwd = std::fs::read_to_string("/etc/passwd")?;
        let mut accounts = LocalAccounts {
            primary_groups: Vec::new(),
            users: Vec::new(),
        };
        for line in passwd.lines() {
            let fields: Vec<&str> = line.split(':').collect();
            if let [name, _, uid, gid, ..] = fields.as_slice()
                && let (Ok(uid), Ok(gid)) = (uid.parse::<u32>(), gid.parse::<u32>())
            {
                accounts.users.push(((*name).to_owned(), uid));
                accounts.primary_groups.push(((*name).to_owned(), gid));
            }
        }
        Ok(Some(accounts))
    }
}

#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "`NativeHost` starts PowerShell and reads `SystemRoot` here"
)]
mod windows {
    use std::io::{self, BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::Mutex;

    use weavon_ast::Text;

    use super::{Accounts, EntryAccess, WindowsAccounts};

    /// Each query line holds the paths in UTF-8 and base64, with a comma
    /// between two paths, so no path character can end a string of the
    /// script. The script has no double quote, so the command line keeps it
    /// as one argument.
    const SCRIPT: &str = "$ErrorActionPreference='Stop';\
        [Console]::OutputEncoding=New-Object Text.UTF8Encoding $false;\
        $t=[System.Security.Principal.SecurityIdentifier];\
        $n=[System.Security.Principal.NTAccount];\
        function N($s){try{$s.Translate($n).Value}catch{''}};\
        function W($s){[Console]::Out.WriteLine($s)};\
        W ('U '+[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value);\
        while($null -ne ($l=[Console]::In.ReadLine())){\
        try{foreach($b in $l.Split(',')){\
        $p=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b));\
        $i=Get-Item -LiteralPath $p -Force;\
        $k='F';if($i.Attributes -band [IO.FileAttributes]::ReparsePoint){$k='L'}elseif($i.PSIsContainer){$k='D'};\
        $a=Get-Acl -LiteralPath $p;$o=$a.GetOwner($t);\
        W ('E '+$k+' '+$o.Value+' '+(N $o));\
        foreach($r in $a.GetAccessRules($true,$true,$t)){\
        W ('A '+$r.AccessControlType.value__+' '+$r.FileSystemRights.value__+' '+$r.PropagationFlags.value__+' '+$r.IdentityReference.Value+' '+(N $r.IdentityReference))}};\
        W '.'}catch{W ('X '+($_.Exception.Message -replace '\\s+',' '))}}";

    /// One PowerShell process for each run of Weavon. It ends when Weavon
    /// closes its input, also when Weavon stops.
    struct Session {
        _child: Child,
        input: ChildStdin,
        output: BufReader<ChildStdout>,
        user: String,
    }

    static SESSION: Mutex<Option<Session>> = Mutex::new(None);

    impl Session {
        fn start() -> io::Result<Session> {
            let mut child = Command::new(system_program("WindowsPowerShell\\v1.0\\powershell.exe"))
                .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                return Err(io::Error::other("PowerShell has no pipe"));
            };
            let mut output = BufReader::new(output);
            let first = read_line(&mut output)?;
            let user = first
                .strip_prefix("U ")
                .filter(|sid| sid.starts_with("S-1-"))
                .ok_or_else(|| io::Error::other("PowerShell gave no SID of the user"))?
                .to_owned();
            Ok(Session {
                _child: child,
                input,
                output,
                user,
            })
        }

        fn query(&mut self, paths: &[&str]) -> io::Result<String> {
            let line = paths
                .iter()
                .map(|path| base64(path.as_bytes()))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(self.input, "{line}")?;
            self.input.flush()?;
            let mut out = String::new();
            loop {
                let line = read_line(&mut self.output)?;
                if line == "." {
                    return Ok(out);
                }
                if let Some(error) = line.strip_prefix("X ") {
                    return Err(io::Error::other(error.to_owned()));
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
    }

    fn read_line(output: &mut BufReader<ChildStdout>) -> io::Result<String> {
        let mut line = String::new();
        if output.read_line(&mut line)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "PowerShell stopped",
            ));
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_owned())
    }

    fn with_session<T>(work: impl FnOnce(&mut Session) -> io::Result<T>) -> io::Result<T> {
        let mut slot = SESSION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(Session::start()?);
        }
        let Some(session) = slot.as_mut() else {
            return Err(io::Error::other("PowerShell did not start"));
        };
        let result = work(session);
        if result
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::UnexpectedEof)
        {
            *slot = None;
        }
        result
    }

    pub(crate) fn entry_access(paths: &[&str]) -> io::Result<Vec<EntryAccess>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let output = with_session(|session| session.query(paths))?;
        let entries = super::parse_windows(&output);
        if entries.len() != paths.len() {
            return Err(io::Error::other(
                "PowerShell did not give the permissions of each path",
            ));
        }
        Ok(entries)
    }

    pub(crate) fn accounts() -> io::Result<Accounts> {
        let user = with_session(|session| Ok(session.user.clone()))?;
        Ok(Accounts::Windows(WindowsAccounts {
            user: Text::from(user),
        }))
    }

    /// A program in the `System32` folder of Windows, so that no folder of
    /// the `PATH` can give another program with the same name.
    fn system_program(name: &str) -> String {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
        format!("{root}\\System32\\{name}")
    }

    fn base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let value = chunk.iter().enumerate().fold(0u32, |value, (index, byte)| {
                value | (u32::from(*byte) << (16 - 8 * index))
            });
            for index in 0..4 {
                if index <= chunk.len() {
                    out.push(char::from(
                        ALPHABET[((value >> (18 - 6 * index)) & 63) as usize],
                    ));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::base64;

        #[test]
        fn base64_gives_the_standard_text() {
            assert_eq!(base64(b""), "");
            assert_eq!(base64(b"f"), "Zg==");
            assert_eq!(base64(b"fo"), "Zm8=");
            assert_eq!(base64(b"foo"), "Zm9v");
            assert_eq!(base64("C:\\\u{e9}".as_bytes()), "Qzpcw6k=");
        }
    }
}

/// The ID of a named entry of a Linux access control list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "tested on each system")
)]
enum AclId {
    User(u32),
    Group(u32),
}

/// Reads the value of the Linux extended attribute
/// `system.posix_acl_access`: the version 2 as a 32-bit word, then one
/// entry of 8 bytes for each rule: a 16-bit tag, 16-bit permissions and a
/// 32-bit ID, little-endian. Returns each named user and group with the
/// write permission that the mask keeps, or `None` for a value of another
/// form.
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "tested on each system")
)]
fn posix_acl_writers(bytes: &[u8]) -> Option<Vec<AclId>> {
    const USER: u16 = 0x02;
    const GROUP: u16 = 0x08;
    const MASK: u16 = 0x10;
    const WRITE: u16 = 0x02;
    let (version, rest) = bytes.split_first_chunk::<4>()?;
    let (entries, tail) = rest.as_chunks::<8>();
    if u32::from_le_bytes(*version) != 2 || !tail.is_empty() {
        return None;
    }
    let entries: Vec<(u16, u16, u32)> = entries
        .iter()
        .map(|entry| {
            (
                u16::from_le_bytes([entry[0], entry[1]]),
                u16::from_le_bytes([entry[2], entry[3]]),
                u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]),
            )
        })
        .collect();
    let mask = entries
        .iter()
        .find(|(tag, _, _)| *tag == MASK)
        .map_or(WRITE, |(_, perm, _)| *perm);
    Some(
        entries
            .into_iter()
            .filter(|(_, perm, _)| perm & mask & WRITE != 0)
            .filter_map(|(tag, _, id)| match tag {
                USER => Some(AclId::User(id)),
                GROUP => Some(AclId::Group(id)),
                _ => None,
            })
            .collect(),
    )
}

/// Reads the output of the PowerShell script of the Windows host: one
/// `E kind sid name` line for each path, and one `A type rights propagation
/// sid name` line for each rule of its access control list. A deny entry
/// and an entry that applies only to children do not count.
#[cfg_attr(not(windows), allow(dead_code, reason = "tested on each system"))]
fn parse_windows(output: &str) -> Vec<EntryAccess> {
    let account = |sid: &str, name: Option<&str>| WindowsAccount {
        sid: sid.into(),
        name: name.unwrap_or_default().trim().into(),
    };
    let mut entries: Vec<WindowsEntry> = Vec::new();
    for line in output.lines() {
        let mut fields = line.trim_end().splitn(6, ' ');
        match fields.next() {
            Some("E") => {
                let (Some(kind), Some(sid)) = (fields.next(), fields.next()) else {
                    continue;
                };
                let rest: Vec<&str> = fields.collect();
                entries.push(WindowsEntry {
                    kind: match kind {
                        "D" => PathKind::Directory,
                        "L" => PathKind::SymbolicLink,
                        _ => PathKind::File,
                    },
                    owner: account(sid, Some(&rest.join(" "))),
                    grants: Vec::new(),
                });
            }
            Some("A") => {
                let (Some(kind), Some(rights), Some(propagation), Some(sid)) =
                    (fields.next(), fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                let inherit_only = !matches!(propagation.parse::<u32>(), Ok(bits) if bits & 2 == 0);
                let Ok(rights) = rights.parse::<i64>() else {
                    continue;
                };
                if kind == "0"
                    && !inherit_only
                    && let Some(entry) = entries.last_mut()
                {
                    entry.grants.push(WindowsGrant {
                        account: account(sid, fields.next()),
                        rights: u32::try_from(rights & 0xFFFF_FFFF).unwrap_or(u32::MAX),
                    });
                }
            }
            _ => {}
        }
    }
    entries.into_iter().map(EntryAccess::Windows).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posix_acl(entries: &[(u16, u16, u32)]) -> Vec<u8> {
        let mut bytes = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in entries {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(perm.to_le_bytes());
            bytes.extend(id.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn the_linux_parse_keeps_each_named_writer_that_the_mask_keeps() {
        const ANY: u32 = u32::MAX;
        let base = [(0x01, 7, ANY), (0x04, 5, ANY), (0x20, 5, ANY)];
        assert_eq!(posix_acl_writers(&posix_acl(&base)), Some(Vec::new()));
        let named = [
            (0x01, 7, ANY),
            (0x02, 6, 1002),
            (0x02, 4, 1003),
            (0x04, 5, ANY),
            (0x08, 7, 20),
            (0x10, 7, ANY),
            (0x20, 5, ANY),
        ];
        assert_eq!(
            posix_acl_writers(&posix_acl(&named)),
            Some(vec![AclId::User(1002), AclId::Group(20)])
        );
        let mut masked = named;
        masked[5] = (0x10, 5, ANY);
        assert_eq!(posix_acl_writers(&posix_acl(&masked)), Some(Vec::new()));
        assert_eq!(posix_acl_writers(&[1, 0, 0, 0]), None);
        assert_eq!(posix_acl_writers(&posix_acl(&base)[..7]), None);
    }

    #[test]
    fn the_windows_parse_keeps_each_allow_rule_of_the_entry_itself() {
        let entries = parse_windows(
            "E D S-1-5-32-544 BUILTIN\\Administrators\n\
             A 0 2032127 0 S-1-5-18 NT AUTHORITY\\SYSTEM\n\
             A 1 278 0 S-1-1-0 Everyone\n\
             A 0 268435456 2 S-1-3-0 CREATOR OWNER\n\
             A 0 -1610612736 0 S-1-5-11\n\
             E F S-1-5-21-1 \n",
        );
        let account = |sid: &str, name: &str| WindowsAccount {
            sid: sid.into(),
            name: name.into(),
        };
        assert_eq!(
            entries,
            vec![
                EntryAccess::Windows(WindowsEntry {
                    kind: PathKind::Directory,
                    owner: account("S-1-5-32-544", "BUILTIN\\Administrators"),
                    grants: vec![
                        WindowsGrant {
                            account: account("S-1-5-18", "NT AUTHORITY\\SYSTEM"),
                            rights: 2_032_127,
                        },
                        WindowsGrant {
                            account: account("S-1-5-11", ""),
                            rights: 0xA000_0000,
                        },
                    ],
                }),
                EntryAccess::Windows(WindowsEntry {
                    kind: PathKind::File,
                    owner: account("S-1-5-21-1", ""),
                    grants: Vec::new(),
                }),
            ]
        );
    }
}
