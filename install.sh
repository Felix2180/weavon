#!/bin/sh
# Installs the weavon program from a GitHub Release of Weavon.
#
#   curl -fsSL https://weavon.org/install.sh | sh
#   curl -fsSL https://weavon.org/install.sh | sh -s -- --as-pandoc
#   curl -fsSL https://weavon.org/install.sh | sh -s -- --version v0.3.0 --dir ~/.local/bin
#
# Run with --help for all options. The script needs only a POSIX shell,
# curl or wget, tar, and sha256sum, shasum or openssl.
set -eu

REPO_URL="https://github.com/weavon/weavon"
API_URL="https://api.github.com/repos/weavon/weavon/releases/latest"

version="${WEAVON_VERSION:-}"
install_dir="${WEAVON_INSTALL_DIR:-${HOME:-}/.local/bin}"
base_url="${WEAVON_RELEASE_BASE_URL:-$REPO_URL/releases/download}"
target="${WEAVON_TARGET:-}"
as_pandoc=0
case "${WEAVON_AS_PANDOC:-0}" in 1 | true | yes) as_pandoc=1 ;; esac
force=0
uninstall=0
no_modify_path=0
case "${WEAVON_NO_MODIFY_PATH:-0}" in 1 | true | yes) no_modify_path=1 ;; esac
work=""
staged=""

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != "dumb" ]; then
  bold=$(printf '\033[1m')
  green=$(printf '\033[32m')
  yellow=$(printf '\033[33m')
  red=$(printf '\033[31m')
  reset=$(printf '\033[0m')
else
  bold=""
  green=""
  yellow=""
  red=""
  reset=""
fi

say() {
  printf '%s\n' "${green}weavon:${reset} $*"
}

note() {
  printf '%s\n' "${yellow}weavon:${reset} $*"
}

fail() {
  printf '%s\n' "${red}weavon: error:${reset} $*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Install weavon from a GitHub Release.

Usage: install.sh [OPTIONS]
       curl -fsSL https://weavon.org/install.sh | sh -s -- [OPTIONS]

Options:
  --version TAG   Install the release TAG, for example v0.3.0 (default: the latest).
  --dir DIR       Install into DIR (default: ~/.local/bin).
  --as-pandoc        Also make DIR/pandoc a link to weavon (drop-in mode).
  --force            Replace a DIR/pandoc that is not a link to weavon.
  --no-modify-path   Do not add DIR to your shell profile PATH.
  --uninstall        Remove DIR/weavon and the DIR/pandoc link to weavon.
  -h, --help         Show this text.

Environment:
  WEAVON_VERSION, WEAVON_INSTALL_DIR, WEAVON_AS_PANDOC=1 and
  WEAVON_NO_MODIFY_PATH=1 set the same values as the options.
  WEAVON_RELEASE_BASE_URL replaces
  https://github.com/weavon/weavon/releases/download. WEAVON_TARGET
  replaces the detected target, for example x86_64-apple-darwin,
  x86_64-unknown-linux-musl or aarch64-unknown-linux-musl. NO_COLOR
  turns off the colours.
EOF
}

need_value() {
  [ "$#" -ge 2 ] && [ -n "$2" ] || fail "option $1 needs a value. Run with --help for the options."
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      need_value "$@"
      version="$2"
      shift
      ;;
    --version=*) version="${1#*=}" ;;
    --dir)
      need_value "$@"
      install_dir="$2"
      shift
      ;;
    --dir=*) install_dir="${1#*=}" ;;
    --as-pandoc) as_pandoc=1 ;;
    --force) force=1 ;;
    --no-modify-path) no_modify_path=1 ;;
    --uninstall) uninstall=1 ;;
    -h | --help)
      usage
      exit 0
      ;;
    *) fail "unknown option '$1'. Run with --help for the options." ;;
  esac
  shift
done

[ -n "$install_dir" ] || fail "no install folder. Set HOME or use --dir DIR."
# Match a literal leading tilde from --dir or WEAVON_INSTALL_DIR.
# shellcheck disable=SC2088
case "$install_dir" in
  "~") install_dir="${HOME:-}" ;;
  "~/"*) install_dir="${HOME:-}/${install_dir#"~/"}" ;;
esac

has() {
  command -v "$1" >/dev/null 2>&1
}

cleanup() {
  if [ -n "$staged" ]; then
    rm -f "$staged"
  fi
  if [ -n "$work" ]; then
    rm -rf "$work"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Writes the body of URL $1 to the file $2.
download() {
  if has curl; then
    case "$1" in
      https://*) curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$2" "$1" ;;
      *) curl -fsSL --retry 3 -o "$2" "$1" ;;
    esac
  elif has wget; then
    wget -q -O "$2" "$1"
  else
    fail "curl or wget is necessary. Install one of them and run the installer again."
  fi
}

# Prints the tag of the latest release.
latest_tag() {
  tag=""
  if has curl; then
    tag=$(curl -fsSLI --proto '=https' --tlsv1.2 -o /dev/null -w '%{url_effective}' "$REPO_URL/releases/latest" 2>/dev/null || true)
  elif has wget; then
    tag=$(wget -q -S --spider "$REPO_URL/releases/latest" 2>&1 | sed -n 's/^ *[Ll]ocation: *//p' | tail -n 1 || true)
  fi
  tag=$(printf '%s' "${tag##*/}" | tr -d '\r')
  case "$tag" in
    v[0-9]*) ;;
    *)
      json="$work/latest.json"
      download "$API_URL" "$json" 2>/dev/null || true
      tag=$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$json" 2>/dev/null | head -n 1)
      ;;
  esac
  case "$tag" in
    v[0-9]*) printf '%s\n' "$tag" ;;
    *) fail "could not find the latest release. Use --version TAG, for example --version v0.3.0." ;;
  esac
}

validate_version() {
  nl=$(printf '\n_')
  nl=${nl%_}
  case "$1" in
    *"$nl"*) fail "invalid version '$1'. Use a release tag such as v0.3.0." ;;
  esac
  printf '%s\n' "$1" | grep -Eq '^v?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' ||
    fail "invalid version '$1'. Use a release tag such as v0.3.0."
}

is_android_linux() {
  [ "$(uname -o 2>/dev/null || true)" = "Android" ] ||
    [ -n "${ANDROID_ROOT:-}" ] ||
    [ -e /system/bin/linker64 ]
}

is_musl_linux() {
  ldd_out=$(ldd --version 2>&1 || true)
  if printf '%s\n' "$ldd_out" | grep -qi musl; then
    return 0
  fi
  if printf '%s\n' "$ldd_out" | grep -qiE 'glibc|gnu libc'; then
    return 1
  fi
  for loader in /lib/ld-musl-*.so.1; do
    [ -e "$loader" ] && return 0
  done
  return 1
}

# Returns success when glibc is older than 2.35 (the Ubuntu 22.04 baseline of
# the GNU Linux archives), so older distributions use the static musl build.
glibc_below_235() {
  ver=$( (ldd --version 2>&1 || true) | head -n 1 | sed -n 's/.* \([0-9][0-9]*\.[0-9][0-9]*\)$/\1/p')
  [ -n "$ver" ] || return 1
  major=${ver%%.*}
  minor=${ver#*.}
  [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 35 ]; }
}

detect_target() {
  os=$(uname -s)
  arch=$(uname -m)
  case "$os" in
    Darwin)
      os_part="apple-darwin"
      # A shell under Rosetta 2 reports x86_64 on Apple silicon.
      if [ "$arch" = "x86_64" ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = "1" ]; then
        arch="arm64"
      fi
      ;;
    Linux)
      if is_android_linux || is_musl_linux || glibc_below_235; then
        os_part="unknown-linux-musl"
      else
        os_part="unknown-linux-gnu"
      fi
      ;;
    MINGW* | MSYS* | CYGWIN* | Windows_NT)
      fail "use install.ps1 on Windows: irm https://weavon.org/install.ps1 | iex"
      ;;
    *) fail "no release build for the operating system '$os'. Run 'cargo install weavon-cli' instead." ;;
  esac
  case "$arch" in
    arm64 | aarch64) arch_part="aarch64" ;;
    x86_64 | amd64) arch_part="x86_64" ;;
    *) fail "no release build for the processor '$arch'. Run 'cargo install weavon-cli' instead." ;;
  esac
  printf '%s\n' "$arch_part-$os_part"
}

# Prints the SHA-256 checksum of the file $1 in lower case.
sha256_of() {
  if has sha256sum; then
    sha256sum "$1" | awk '{ print $1 }'
  elif has shasum; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  elif has openssl; then
    openssl dgst -sha256 -r "$1" | awk '{ print $1 }'
  else
    fail "sha256sum, shasum or openssl is necessary to check the download."
  fi
}

# Returns success when the file $1 is a link to weavon in the same folder.
is_weavon_link() {
  [ -L "$1" ] || return 1
  case "$(readlink "$1")" in
    weavon | ./weavon | "$install_dir/weavon") return 0 ;;
    *) return 1 ;;
  esac
}

run_uninstall() {
  removed=0
  if [ -e "$install_dir/weavon" ] || [ -L "$install_dir/weavon" ]; then
    rm -f "$install_dir/weavon"
    say "removed $install_dir/weavon"
    removed=1
  fi
  if is_weavon_link "$install_dir/pandoc"; then
    rm -f "$install_dir/pandoc"
    say "removed the link $install_dir/pandoc"
    removed=1
  elif [ -e "$install_dir/pandoc" ]; then
    note "kept $install_dir/pandoc, because it is not a link to weavon"
  fi
  if [ "$removed" -eq 0 ]; then
    say "nothing to remove in $install_dir"
  fi
}

# Stops before any change when DIR/pandoc exists and is not a link to weavon.
check_pandoc_link() {
  link="$install_dir/pandoc"
  if [ -d "$link" ] && [ ! -L "$link" ]; then
    fail "$link is a folder. Remove it, or install without --as-pandoc."
  fi
  if { [ -e "$link" ] || [ -L "$link" ]; } && ! is_weavon_link "$link" && [ "$force" -ne 1 ]; then
    fail "$link exists and is not a link to weavon. Weavon changed nothing.
  Run the installer again with --force to replace it, or install into a
  different folder with --dir DIR."
  fi
}

link_pandoc() {
  link="$install_dir/pandoc"
  if [ -e "$link" ] || [ -L "$link" ]; then
    if ! is_weavon_link "$link"; then
      note "replacing $link (--force)"
    fi
    rm -f "$link"
  fi
  ln -s weavon "$link"
  say "linked $link -> weavon (drop-in mode)"
  found=$(command -v pandoc 2>/dev/null || true)
  if [ -n "$found" ] && [ "$found" != "$link" ]; then
    note "$found comes first on your PATH, so the pandoc command still runs it."
  fi
}

print_manual_path_help() {
  shell_name=$(basename "${SHELL:-sh}")
  note "$install_dir is not on your PATH. Add it with this command, then open a new shell."
  case "$shell_name" in
    zsh) printf '\n  %s\n\n' "echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.zshrc" ;;
    bash)
      if [ "$(uname -s)" = "Darwin" ]; then
        printf '\n  %s\n\n' "echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.bash_profile"
      else
        printf '\n  %s\n\n' "echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.bashrc"
      fi
      ;;
    fish) printf '\n  %s\n\n' "fish_add_path '$install_dir'" ;;
    *) printf '\n  %s\n\n' "echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.profile" ;;
  esac
}

configure_path() {
  case ":${PATH:-}:" in
    *":$install_dir:"*)
      found=$(command -v weavon 2>/dev/null || true)
      if [ -n "$found" ] && [ "$found" != "$install_dir/weavon" ]; then
        note "$found comes first on your PATH. Remove it or move $install_dir earlier on the PATH."
      fi
      return 0
      ;;
  esac
  if [ "$no_modify_path" -eq 1 ] || [ -z "${HOME:-}" ]; then
    print_manual_path_help
    return 0
  fi
  shell_name=$(basename "${SHELL:-sh}")
  case "$shell_name" in
    zsh)
      profile="$HOME/.zshrc"
      path_line="export PATH=\"$install_dir:\$PATH\""
      reload_cmd=". \"$profile\""
      ;;
    bash)
      if [ "$(uname -s)" = "Darwin" ]; then
        profile="$HOME/.bash_profile"
      else
        profile="$HOME/.bashrc"
      fi
      path_line="export PATH=\"$install_dir:\$PATH\""
      reload_cmd=". \"$profile\""
      ;;
    fish)
      profile="$HOME/.config/fish/config.fish"
      path_line="fish_add_path '$install_dir'"
      reload_cmd="source \"$profile\""
      ;;
    *)
      profile="$HOME/.profile"
      path_line="export PATH=\"$install_dir:\$PATH\""
      reload_cmd=". \"$profile\""
      ;;
  esac
  if [ -f "$profile" ] && grep -Fq "$install_dir" "$profile" 2>/dev/null; then
    say "$profile already adds $install_dir to PATH. Run '$reload_cmd' or open a new shell."
    return 0
  fi
  profile_dir=$(dirname "$profile")
  if mkdir -p "$profile_dir" 2>/dev/null && {
    [ ! -e "$profile" ] || [ -w "$profile" ]
  }; then
    if [ -s "$profile" ]; then
      printf '\n' >> "$profile"
    fi
    printf '# Added by weavon installer\n%s\n' "$path_line" >> "$profile"
    say "added $install_dir to PATH in $profile"
    say "to use weavon in this shell, run: ${bold}$reload_cmd${reset} (or open a new shell)"
    return 0
  fi
  print_manual_path_help
}

if [ "$uninstall" -eq 1 ]; then
  run_uninstall
  exit 0
fi

if [ "$as_pandoc" -eq 1 ]; then
  check_pandoc_link
fi

if [ -n "$version" ]; then
  validate_version "$version"
fi

work=$(mktemp -d 2>/dev/null || mktemp -d -t weavon)
[ -d "$work" ] || fail "could not make a temporary folder."

[ -n "$target" ] || target=$(detect_target)
[ -n "$version" ] || version=$(latest_tag)
validate_version "$version"
case "$version" in
  v*) tag="$version" ;;
  *) tag="v$version" ;;
esac

archive="weavon-$tag-$target.tar.gz"
url="$base_url/$tag/$archive"
say "installing ${bold}weavon $tag${reset} for $target"
if ! download "$url" "$work/$archive"; then
  case "$target" in
    *-unknown-linux-musl)
      fail "could not download $url. Static Linux musl archives are published for releases after v0.2.0; install a newer release with --version TAG, or run 'cargo install weavon-cli'."
      ;;
    *)
      fail "could not download $url. Check the version with --version, or see $REPO_URL/releases."
      ;;
  esac
fi
download "$url.sha256" "$work/$archive.sha256" ||
  fail "could not download $url.sha256."

expected=$(awk 'NR == 1 { print $1 }' "$work/$archive.sha256" | tr 'A-F' 'a-f' | tr -d '\r')
actual=$(sha256_of "$work/$archive" | tr 'A-F' 'a-f')
if [ "${#expected}" -ne 64 ] || [ "$expected" != "$actual" ]; then
  rm -f "$work/$archive"
  fail "the SHA-256 checksum of $archive does not match.
  expected: $expected
  actual:   $actual
  Weavon installed nothing. Try again later, or report the problem at $REPO_URL/issues."
fi
say "checked the SHA-256 checksum"

mkdir "$work/unpacked"
tar -xzf "$work/$archive" -C "$work/unpacked" || fail "could not unpack $archive."
binary="$work/unpacked/weavon-$tag-$target/weavon"
if [ ! -f "$binary" ]; then
  binary=$(find "$work/unpacked" -type f -name weavon | head -n 1)
fi
[ -n "$binary" ] && [ -f "$binary" ] || fail "$archive has no weavon program."
chmod 0755 "$binary"
"$binary" --version >/dev/null 2>&1 ||
  fail "the downloaded program does not run on this computer ($target). Weavon installed nothing."

mkdir -p "$install_dir" || fail "could not make $install_dir. Use --dir DIR."
dest="$install_dir/weavon"
if [ -d "$dest" ]; then
  fail "$dest is a folder. Remove it, or install into a different folder with --dir DIR."
fi
staged="$install_dir/.weavon.install.$$"
cp "$binary" "$staged" || fail "could not write to $install_dir. Use --dir DIR."
chmod 0755 "$staged"
mv -f "$staged" "$dest"
staged=""
version_out=$("$dest" --version) ||
  fail "installed $dest, but it failed to run. Check your permissions and try again."
installed=$(printf '%s\n' "$version_out" | head -n 1)
say "installed ${bold}$installed${reset} to $dest"

if [ "$as_pandoc" -eq 1 ]; then
  link_pandoc
fi

configure_path
say "try it:    ${bold}echo '# Hello' | weavon -t html${reset}"
say "next step: ${bold}weavon doctor${reset}"
