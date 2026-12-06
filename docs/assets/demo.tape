# Regenerate docs/assets/demo.gif (needs vhs and ttyd, and xle on PATH or the Claude Code plugin):
#   vhs docs/assets/demo.tape        (run from the repository root)
# The commands are the ones an agent runs through xle; every output line is real
# (long lines are wrapped at spaces to fit the frame; the hidden first run unpacks the engine).

Output docs/assets/demo.gif

Set Shell "bash"
Set FontSize 15
Set Width 1180
Set Height 560
Set Padding 24
Set Theme "Catppuccin Mocha"
Set TypingSpeed 18ms
Set WindowBar Colorful

Hide
Type `export PATH="$(ls -d "$HOME"/.claude/plugins/cache/xle/xle/*/bin 2>/dev/null | tail -1):$PATH"` Enter
Type `xle summary docs/samples/monthly-report.xlsx >/dev/null 2>&1; xle() { command xle "$@" 2>&1 | fold -s -w 108; }` Enter
Type `D=$(mktemp -d) && cp docs/samples/monthly-report.xlsx "$D"/ && cd "$D" && export PS1='$ ' && clear` Enter
Show

Type "# You: add October to monthly-report.xlsx (revenue 48200, costs 39100) and show what changed"
Sleep 1.2s
Enter
Type "# Your agent reads the workbook first:"
Enter
Type "xle summary monthly-report.xlsx"
Sleep 300ms
Enter
Sleep 3s
Type "# then edits three cells, recalculates, and proves nothing else moved:"
Enter
Type "xle set monthly-report.xlsx -o october.xlsx 'Data!B11=48200' 'Data!C11=39100' 'ReportMonth=October 2026'"
Sleep 300ms
Enter
Sleep 7s
