# Made-up sessions for the README's GIF, so no real session is ever recorded.
# Sourced by demo.tape: builds them in a temporary folder and points claude-sessions at it.

demo=${TMPDIR:-/tmp}/claude-sessions-demo
rm -rf "$demo" && mkdir -p "$demo/projects/demo" "$demo/bin"

# One transcript: id, title, folder, branch, age in minutes, then what was said, turn by turn.
session() {
  local id=$1 title=$2 cwd=$3 branch=$4 minutes=$5; shift 5
  local file="$demo/projects/demo/$id.jsonl" role=user
  printf '{"type":"custom-title","customTitle":"%s"}\n' "$title" >"$file"
  for said in "$@"; do
    printf '{"type":"%s","cwd":"%s","gitBranch":"%s","message":{"content":"%s"}}\n' "$role" "$cwd" "$branch" "$said" >>"$file"
    if [ "$role" = user ]; then role=assistant; else role=user; fi
  done
  # BSD date (macOS), else GNU date (Linux).
  touch -t "$(date -v-"${minutes}"M +%Y%m%d%H%M 2>/dev/null || date -d "-${minutes} minutes" +%Y%m%d%H%M)" "$file"
}

session 4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11 checkout-api /Users/demo/Projects/backend fix/refunds 120 \
  "Refunds are off by a cent on some orders." \
  "Found it: we round each line item, so the refund rounding happens before tax. Moving it after the total fixes the cent."
session 8a3e5d27-6c90-4f1b-b2e4-91c7d0a6f532 "billing notes" /Users/demo/Projects/billing main 4320 \
  "Summarise the call with finance." \
  "Done. Key points: we agreed the refund window is 30 days, and invoices move to the 1st of the month."
session c27b9f04-3e18-4d6a-8f2c-5a0b1e9d7346 "flaky login test" /Users/demo/Projects/web main 35 \
  "The login test fails one run in ten." \
  "It waits for the button before the session cookie is set. I made it wait for the cookie instead; 50 runs, no failures."
session e9d04b6f-72a1-4c58-a3f0-6b2e8c1d9f07 "release notes" /Users/demo/Projects/app main 1500 \
  "Draft the notes for 2.3." \
  "Here is a draft: faster search, a dark mode, and three fixes from the issue tracker."
session 15a8c3d2-9f47-4e06-b1d9-7c3a2e5f8b64 "migrate to Postgres 17" /Users/demo/Projects/infra main 600 \
  "Plan the database upgrade." \
  "Plan: dump and restore on a copy first, check the extensions, then a 10 minute window on Sunday."

# A stand-in for `claude agents --json`: checkout-api is running and idle; nothing else runs.
cat >"$demo/bin/claude" <<'JSON'
#!/bin/sh
[ "$1" = agents ] || exit 1
echo '[{"sessionId":"4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11","pid":999999,"status":"idle","kind":"interactive","cwd":"/Users/demo/Projects/backend"}]'
JSON
chmod +x "$demo/bin/claude"

export CLAUDE_CONFIG_DIR=$demo
export CLAUDE_SESSIONS_CLAUDE_BIN=$demo/bin/claude
export HOME=/Users/demo
export PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/release:$PATH"
export PS1='$ '
