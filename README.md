# claude-sessions

Search every past Claude Code session from any terminal, and open one where you are.

![Searching for "refund", then "cookie", in made-up sessions](demo/demo.gif)

Claude Code's own `claude --resume` lists the sessions of one folder by title. This searches
the words of every conversation in every folder, then:

- **Enter** on an ended session resumes it right here, in its own folder (`claude --resume`).
- **Enter** on a running session brings it to the front where it runs: tmux, cmux, WezTerm,
  iTerm2 or Terminal.app. In any other terminal (Ghostty, Kitty, …) it says which one, and ^F
  continues it here as a fork instead. A running session is never started a second time.
- **^F** forks it: a new session that continues from it (`--fork-session`).
- **^Y** copies its id.

Each result shows its title, whether it runs (and whether in the background) and its short
id; under that its folder and branch, where it matched, when it was last used and its size on
disk (its transcript and its folder: subagents, large tool output). Ages and sizes are
coloured: an age up to 3 days bright, under a month dim, under 3 months yellow, older red; a
size under 10 MB dim, 10 to 100 MB yellow, over 100 MB red.

It is one small binary with no runtime. It never sends anything anywhere, and changes files
only when you run `rm` or `keep`.

## Install

One file, nothing else to install. Pick your system: the line puts `claude-sessions` in
`/usr/local/bin`.

### macOS (Apple silicon and Intel)

```sh
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-macos.tar.gz | sudo tar -xz -C /usr/local/bin claude-sessions
```

A binary downloaded in a browser instead is blocked once as unsigned; allow it with
`xattr -d com.apple.quarantine /usr/local/bin/claude-sessions`.

### Linux x86_64

```sh
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-linux-x86_64.tar.gz | sudo tar -xz -C /usr/local/bin claude-sessions
```

### Linux arm64

```sh
curl -fsSL https://github.com/hesambayat/claude-sessions-cli/releases/latest/download/claude-sessions-linux-arm64.tar.gz | sudo tar -xz -C /usr/local/bin claude-sessions
```

### From source

```sh
cargo install --git https://github.com/hesambayat/claude-sessions-cli
```

Needs [Claude Code](https://claude.com/claude-code) (`claude` on your PATH).

## Use

```sh
claude-sessions                      # pick: type, enter opens, ^F forks, ^Y copies the id
claude-sessions refund rounding      # start with a query
claude-sessions '"refund rounding"'  # in quotes: those words together
claude-sessions --list refund        # plain rows for scripts: id, when, title, folder
claude-sessions rm 0badc0de          # move a session to the Trash, where it can be restored
claude-sessions keep                 # how long Claude Code keeps sessions; keep 365 to change it
claude-sessions --help
```

`rm` takes a full id or 8 or more of its first characters, refuses one that matches more than
one session, and never moves a running session. It moves the transcript and the session's
folder with macOS's `trash` (macOS 15 and newer), or on Linux `gio trash` or `trash-put`.

For scripts: output that is piped lists, as `--list` does, one tab-separated row a match. The
exit code is 0 when something matched, 1 when nothing did (as grep), 2 on an error. A query
that is a command's name goes after `--`: `claude-sessions -- keep going`.

Claude Code quietly deletes sessions it has not used for 30 days, each time it starts. Few
people know. `claude-sessions keep` shows the setting (`cleanupPeriodDays`) and `keep 365` sets
it, changing nothing else in Claude Code's `settings.json`. A session already deleted is gone.

## Search

You rarely remember how something was said, so a session matches when every word you type is
in it somewhere, in any order. Case, accents and punctuation do not matter. Words in quotes
must appear together, as typed.

| You type | Finds a session that says |
|---|---|
| `refund rounding` | "the rounding of each refund" |
| `rounding refund` | "fix the refund rounding bug" |
| `cafe checkout api` | "Café orders … checkout-API" |
| `"refund rounding"` | "refund rounding", but not "rounding of each refund" |
| `fund` | "refund" (part of a word matches) |
| `refnd` | nothing: typos are not forgiven |

The best fits come first:

1. every word in the title
2. the conversation says it just as you typed it
3. the words close together
4. the words anywhere

Newest first within each. The line under a result shows where it matched, as it was written.

Searched: titles, ids, folders, branches, your prompts and Claude's replies. Not searched:
tool calls and their output, subagents, and context Claude Code adds to a turn.

## Notes

- Where sessions are: `~/.claude/projects`, or `$CLAUDE_CONFIG_DIR/projects`.
- Running sessions come from `claude agents --json`, a research preview of Claude Code.
- cmux answers programs started outside it only when Settings, Automation allows them.
- iTerm2 and Terminal.app are asked through AppleScript: macOS asks once whether this may
  control them. Run claude inside tmux to bring it forward from any terminal.
- `[bg]` marks a background session, as far as `claude agents` still knows: transcripts do not
  record it, so an old background session shows no mark.
- ^Y copies with `pbcopy`, or on Linux `wl-copy`, `xclip` or `xsel`. Without one, or over
  SSH, it asks the terminal to copy (OSC 52): iTerm2, WezTerm, Kitty and Ghostty do; tmux
  passes it on with `set -g set-clipboard on`; Terminal.app does not.
- `NO_COLOR` turns the colours off.
- Every program it asks (`claude`, `ps`, tmux, cmux, `osascript`) has a few seconds to answer,
  so a hung one cannot hang the picker.

## Develop

```sh
cargo run -- refund      # try it
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Unit tests sit beside the code they test (`#[cfg(test)] mod tests`), against its pure parts:
parsers, search, the screen, what opening does. `src/test_support.rs` holds what they share.
`tests/cli.rs` runs the built binary end to end against a made-up Claude Code folder and a
stand-in `claude`. No test reads your own sessions or touches your Trash.
`CLAUDE_SESSIONS_CLAUDE_BIN`, `CLAUDE_SESSIONS_CMUX_BIN` and `CLAUDE_SESSIONS_TRASH_BIN` point
it at other `claude`, `cmux` and Trash programs.

The GIF above: `cargo build --release && vhs demo/demo.tape` (needs
[vhs](https://github.com/charmbracelet/vhs)). It records made-up sessions from `demo/env.sh`,
never your own.

Releasing: set the version in `Cargo.toml`, then push a tag `v<version>`. The release
workflow builds the binaries and publishes a GitHub release with whichever finished. A build
that failed or never got a runner (macOS ones can wait long) is added later by
`gh run rerun <run id> --failed`.

The code, by what it owns: `transcripts` reads the sessions, `search` matches them
(`search/normal` is the form text is compared in), `live` reads what runs now, `open` opens
one (the "never twice" rule lives there), `terminals` knows where a terminal is and brings it
forward, `trash` moves sessions out, `retention` is `keep`, `picker` is the screen, `system`
runs other programs.

Split out of [claude-sessions](https://github.com/hesambayat/claude-sessions), a dashboard
for Claude Code sessions. MIT licensed.
