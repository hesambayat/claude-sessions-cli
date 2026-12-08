#!/bin/sh
# Installs the latest claude-sessions release, or updates it: run it again to update.
#
#   curl -fsSL https://raw.githubusercontent.com/hesambayat/claude-sessions-cli/main/install.sh | sh
#
# Puts the binary in ~/.local/bin (yours, so no password), or in $CLAUDE_SESSIONS_INSTALL_DIR.
# Checks the download against the release's SHA-256 before installing it.
set -eu

REPO="hesambayat/claude-sessions-cli"
INSTALL_DIR="${CLAUDE_SESSIONS_INSTALL_DIR:-${HOME}/.local/bin}"

info() { printf '%s\n' "$*"; }
fail() { printf 'claude-sessions install: %s\n' "$*" >&2; exit 1; }

case "$(uname -s)" in
  Darwin) name="macos" ;; # one binary for Apple silicon and Intel
  Linux)
    case "$(uname -m)" in
      x86_64 | amd64) name="linux-x86_64" ;;
      aarch64 | arm64) name="linux-arm64" ;;
      *) fail "no build for Linux on $(uname -m); try: cargo install --git https://github.com/${REPO}" ;;
    esac
    ;;
  *) fail "no build for $(uname -s): claude-sessions runs on macOS and Linux" ;;
esac

command -v curl >/dev/null 2>&1 || fail "needs curl"
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  fail "needs sha256sum or shasum to check the download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

archive="claude-sessions-${name}.tar.gz"
url="https://github.com/${REPO}/releases/latest/download/${archive}"
info "Downloading ${archive}…"
curl -fsSL "$url" -o "${tmp}/${archive}" || fail "could not download ${url}"
curl -fsSL "${url}.sha256" -o "${tmp}/${archive}.sha256" || fail "could not download ${url}.sha256"

expected="$(cut -d' ' -f1 "${tmp}/${archive}.sha256")"
[ "$(sha256 "${tmp}/${archive}")" = "$expected" ] || fail "the download does not match its checksum; nothing was installed"

tar -xzf "${tmp}/${archive}" -C "$tmp" claude-sessions
mkdir -p "$INSTALL_DIR"
# Moved in whole, so a running copy keeps its file and the new one takes the name.
mv -f "${tmp}/claude-sessions" "${INSTALL_DIR}/claude-sessions"
chmod +x "${INSTALL_DIR}/claude-sessions"
info "Installed $("${INSTALL_DIR}/claude-sessions" --version) in ${INSTALL_DIR}"

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*)
    # An earlier install elsewhere (older instructions used /usr/local/bin) may come first.
    found="$(command -v claude-sessions || true)"
    if [ -n "$found" ] && [ "$found" != "${INSTALL_DIR}/claude-sessions" ]; then
      info ""
      info "Another copy comes first on your PATH: ${found}"
      info "Remove it to use this one: rm ${found} (with sudo if it is in /usr/local/bin)"
    fi
    ;;
  *)
    info ""
    info "${INSTALL_DIR} is not on your PATH yet. Add it, then open a new terminal:"
    info "  zsh:  echo 'export PATH=\"${INSTALL_DIR}:\$PATH\"' >> ~/.zshrc"
    info "  bash: echo 'export PATH=\"${INSTALL_DIR}:\$PATH\"' >> ~/.bashrc"
    info "  fish: fish_add_path ${INSTALL_DIR}"
    ;;
esac
