# xle

Lossless Excel reads and edits from the command line. Everything you do not edit (charts,
pivots, macros, styles, other cells) is kept byte-for-byte, and every write prints a check.

```sh
npx xle summary report.xlsx
npx xle read report.xlsx 'Sales!A1:F20'
npx xle set report.xlsx -o out.xlsx 'Inputs!B4=1200'
```

Prebuilt for macOS (arm64, x64), Linux (x64, arm64; glibc and musl) and Windows (x64);
no Rust toolchain needed. This package is a launcher for
[`@xlehq/node`](https://github.com/kodatahq/xle). Also available as
`pip install xle` and as a standalone binary on the GitHub releases page.
