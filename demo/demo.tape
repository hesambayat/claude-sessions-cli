# The README's GIF. Needs vhs (brew install vhs) and a release build (cargo build --release).
# Run from the repo root: vhs demo/demo.tape
Output demo/demo.gif

Set Shell "bash"
Set FontSize 18
Set Width 1100
Set Height 380
Set Padding 20
Set TypingSpeed 90ms

Hide
Type "source demo/env.sh && clear"
Enter
Show

Type "claude-sessions"
Sleep 400ms
Enter
Sleep 3.5s
Type "refund"
Sleep 2s
Down
Sleep 1.2s
Up
Sleep 1.2s
Ctrl+U
Type "cookie"
Sleep 2s
Escape
Sleep 800ms
