# Made-up sessions for the README's GIF, so no real session is ever recorded.
# Sourced by demo.tape: builds them in a temporary folder and points claude-sessions at it.

demo=${TMPDIR:-/tmp}/claude-sessions-demo
rm -rf "$demo" && mkdir -p "$demo/projects/demo" "$demo/bin"

# One transcript: id, title, folder, branch, age in minutes, model, tokens of context, MB on
# disk, then what was said, turn by turn.
session() {
  local id=$1 title=$2 cwd=$3 branch=$4 minutes=$5 model=$6 tokens=$7 mb=$8; shift 8
  local file="$demo/projects/demo/$id.jsonl" role=user
  printf '{"type":"custom-title","customTitle":"%s"}\n' "$title" >"$file"
  for said in "$@"; do
    if [ "$role" = user ]; then
      printf '{"type":"user","cwd":"%s","gitBranch":"%s","message":{"content":"%s"}}\n' "$cwd" "$branch" "$said" >>"$file"
      role=assistant
    else
      printf '{"type":"assistant","cwd":"%s","gitBranch":"%s","message":{"model":"%s","content":"%s","usage":{"input_tokens":%s}}}\n' \
        "$cwd" "$branch" "$model" "$said" "$tokens" >>"$file"
      role=user
    fi
  done
  # The last request, which says the effort it was asked for.
  printf '{"type":"api-request","querySource":"repl_main_thread","params":{"model":"%s","output_config":{"effort":"medium"}}}\n' "$model" >>"$file"
  # Its folder (subagents, tool output), for the size shown.
  if [ "$mb" -gt 0 ]; then
    mkdir -p "$demo/projects/demo/$id" && head -c $((mb * 1000000)) /dev/zero >"$demo/projects/demo/$id/subagent.jsonl"
  fi
  # BSD date (macOS), else GNU date (Linux).
  touch -t "$(date -v-"${minutes}"M +%Y%m%d%H%M 2>/dev/null || date -d "-${minutes} minutes" +%Y%m%d%H%M)" "$file"
}

session 4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11 checkout-api /Users/demo/Projects/backend fix/refunds 120 claude-opus-5-5 236000 154 \
  "Refunds are off by a cent on some orders." \
  "Found it: we round each line item, so the refund rounding happens before tax. Moving it after the total fixes the cent."
session 8a3e5d27-6c90-4f1b-b2e4-91c7d0a6f532 "billing notes" /Users/demo/Projects/billing HEAD 4320 claude-sonnet-5-5 24000 1 \
  "Summarise the call with finance." \
  "Done. Key points: we agreed the refund window is 30 days, and invoices move to the 1st of the month."
session c27b9f04-3e18-4d6a-8f2c-5a0b1e9d7346 "flaky login test" /Users/demo/Projects/web main 35 claude-opus-5-5 87000 6 \
  "The login test fails one run in ten." \
  "It waits for the button before the session cookie is set. I made it wait for the cookie instead; 50 runs, no failures."
session e9d04b6f-72a1-4c58-a3f0-6b2e8c1d9f07 "release notes" /Users/demo/Projects/app main 1500 claude-haiku-5-5 12000 0 \
  "Draft the notes for 2.3." \
  "Here is a draft: faster search, a dark mode, and three fixes from the issue tracker."
session 15a8c3d2-9f47-4e06-b1d9-7c3a2e5f8b64 "migrate to Postgres 17" /Users/demo/Projects/infra main 600 claude-opus-5-5 612000 48 \
  "Plan the database upgrade." \
  "Plan: dump and restore on a copy first, check the extensions, then a 10 minute window on Sunday."

# A stand-in for `claude agents --json`: checkout-api is idle, the login test runs in the
# background, the Postgres plan needs you; nothing else runs.
cat >"$demo/bin/claude" <<'JSON'
#!/bin/sh
[ "$1" = agents ] || exit 1
echo '[{"sessionId":"4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11","pid":999999,"status":"idle","kind":"interactive","cwd":"/Users/demo/Projects/backend"},
{"sessionId":"c27b9f04-3e18-4d6a-8f2c-5a0b1e9d7346","pid":999998,"status":"busy","kind":"background","cwd":"/Users/demo/Projects/web"},
{"sessionId":"15a8c3d2-9f47-4e06-b1d9-7c3a2e5f8b64","pid":999997,"status":"waiting","kind":"interactive","cwd":"/Users/demo/Projects/infra"}]'
JSON
chmod +x "$demo/bin/claude"

export CLAUDE_CONFIG_DIR=$demo
export CLAUDE_SESSIONS_CLAUDE_BIN=$demo/bin/claude
export HOME=/Users/demo
export PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/release:$PATH"
export PS1='$ '
