# Regenerate docs/assets/agent-demo.gif (needs vhs, ttyd and Node 18+), from the repository root:
#   vhs docs/assets/agent-demo.tape
# Replays agent-demo.json, a real Claude Code session (Sonnet, xle plugin): the user's request,
# every tool call and result and the reply, verbatim; long results are cut to their first lines
# and the waits are shortened. To record a new session, see the _comment in agent-demo.json.
# Then shrink the palette to stay under 2 MB:
#   ffmpeg -i docs/assets/agent-demo.gif -filter_complex "[0:v]split[a][b];[a]palettegen=max_colors=24:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" -loop 0 /tmp/agent-demo.gif && mv /tmp/agent-demo.gif docs/assets/agent-demo.gif

Output docs/assets/agent-demo.gif

Set Shell "bash"
Set FontSize 14
Set Width 1080
Set Height 660
Set Padding 28
Set Framerate 10
Set PlaybackSpeed 1
Set TypingSpeed 0
Set WindowBar Colorful
Set Theme { "name": "xle", "background": "#0a0d0d", "foreground": "#eef3f2", "cursor": "#2dd4bf", "selection": "#1f2827", "black": "#0a0d0d", "brightBlack": "#7d8987", "red": "#fb923c", "brightRed": "#fb923c", "green": "#2dd4bf", "brightGreen": "#2dd4bf", "yellow": "#ffe28a", "brightYellow": "#ffe28a", "blue": "#5eb8ad", "brightBlue": "#5eb8ad", "magenta": "#9aa6a3", "brightMagenta": "#9aa6a3", "cyan": "#2dd4bf", "brightCyan": "#2dd4bf", "white": "#eef3f2", "brightWhite": "#ffffff" }

Hide
Type "export PS1='' && clear && node docs/assets/agent-demo.mjs"
Enter
Show
Sleep 20s
