# claude-sessions

Search every past Claude Code session from any terminal, and open one where you are.

![Searching for "refund", then "cookie", in made-up sessions](demo/demo.gif)

Claude Code's own `claude --resume` lists the sessions of one folder by title. This searches
the words of every conversation in every folder, then:

- **Enter** on an ended session resumes it right here, in its own folder (`claude --resume`).
- **Enter** on a running session brings it to the front where it runs (cmux, tmux or
  Terminal.app). A running session is never started a second time.
- **^F** forks it: a new session that continues from it (`--fork-session`).

It is one small binary with no runtime, and it only reads: nothing is sent anywhere.

## Install

One file, nothing else to install. Pick yours:

```sh
# macOS (Apple silicon and Intel)
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-macos.tar.gz | tar -xz

# Linux x86_64
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-linux-x86_64.tar.gz | tar -xz

# Linux arm64
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-linux-arm64.tar.gz | tar -xz
```

Then put it on your PATH: `sudo mv claude-sessions /usr/local/bin/`

On macOS, a binary downloaded in a browser instead is blocked once as unsigned; allow it with
`xattr -d com.apple.quarantine claude-sessions`.

From source, with Rust: `cargo install --git https://github.com/hesambayat/claude-sessions-cli`

Needs [Claude Code](https://claude.com/claude-code) (`claude` on your PATH).

## Use

```sh
claude-sessions                  # pick: type to search, enter opens, ^F forks, esc quits
claude-sessions refund rounding  # start with a query
claude-sessions --list refund    # plain rows for scripts: id, when, title, folder
claude-sessions rm 0badc0de      # move a session to the Trash (Put Back restores it)
claude-sessions keep              # how long Claude Code keeps sessions; keep 365 to change it
claude-sessions --help
```

`rm` takes a full id or its first 8 characters, refuses one that matches more than one
session, and never moves a running session.

Claude Code quietly deletes sessions it has not used for 30 days, each time it starts. Few
people know. `claude-sessions keep` shows the setting (`cleanupPeriodDays`) and `keep 365` sets
it, changing nothing else in Claude Code's `settings.json`. A session already deleted is gone.

## Notes

- Where sessions are: `~/.claude/projects`, or `$CLAUDE_CONFIG_DIR/projects`.
- Running sessions come from `claude agents --json`, a research preview of Claude Code.
- cmux answers programs started outside it only when Settings, Automation allows them.
- `NO_COLOR` turns the colours off.

## Develop

```sh
cargo run -- refund      # try it
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

The GIF above: `cargo build --release && vhs demo/demo.tape` (needs
[vhs](https://github.com/charmbracelet/vhs)). It records made-up sessions from `demo/env.sh`,
never your own.

Releasing: set the version in `Cargo.toml`, then push a tag `v<version>`. The release
workflow builds the binary and attaches it to a GitHub release.

The code, by what it owns: `transcripts` reads the sessions, `search` matches them, `live`
reads what runs now, `open` decides what opening does (the "never twice" rule lives there),
`terminals` brings a pane forward, `trash` moves sessions out, `picker` is the screen.

Split out of [claude-sessions](https://github.com/hesambayat/claude-sessions), a dashboard
for Claude Code sessions. MIT licensed.
