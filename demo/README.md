# Demo: xle vs exceljs on your own file

A private web page: pick an `.xlsx`/`.xlsm` (or a sample), choose a few cell edits,
and the server makes the same edits with **xle** and **exceljs 4.4.0**.
You get both files to download and a plain-language list of what each kept or lost
(charts, pivot tables, images, comments, macros, conditional formats, data validation,
cell formatting, formulas, other values), plus file size and time.

The comparison reuses the benchmark analyzer (`bench/analyze.py`) through
`analyze_edits.py`, which only adds support for several edits at once.

## Run

```sh
(cd bindings/node && npm install && npm run build)   # native binding, once
cd demo && npm install
node server.mjs                                      # http://127.0.0.1:8787
```

Needs `python3` (stdlib only). Samples: `samples/demo_chart_styles.xlsx` is committed
(rebuild with `npm run sample`, needs `uv`); the three POI samples are read from
`corpus/.cache/` (run `corpus/fetch.sh`) and are hidden if missing.

## Keep it running, reach it from an iPhone

```sh
demo/install-launchd.sh               # launchd agent (starts at login, restarts on crash)
                                      # + `tailscale serve` on https://<this-mac>.<tailnet>.ts.net/
launchctl kickstart -k gui/$(id -u)/dev.xle.demo   # restart
demo/install-launchd.sh --uninstall   # stop and remove
```

`tailscale serve` only exposes the page to devices on your own tailnet. Never use
`tailscale funnel` or any public tunnel for this. Log: `~/Library/Logs/xle-demo.log`.

## Privacy

Files are written to `$TMPDIR/xle-demo/<random id>/` and deleted 30 minutes
after last use. Nothing leaves the machine.
