# @xlehq/node

Lossless round-trip XLSX editing for Node.js, with a Rust core. Open an existing
`.xlsx`/`.xlsm`, change some cells, save; everything you did not touch comes out
byte-for-byte identical. Also ships the `xle` CLI (`npx -p @xlehq/node xle summary FILE`).

```js
const xe = require('@xlehq/node')
const fs = require('node:fs')
const wb = xe.open(fs.readFileSync('report.xlsx'))
wb.sheet('Summary').cell('B2').value = 42
fs.writeFileSync('report.out.xlsx', wb.save())
```

Prebuilt native addons are pulled in as optional per-platform dependencies
(`@xlehq/node-<platform>`): macOS arm64/x64, Linux x64/arm64 (glibc ≥ 2.17 and musl),
Windows x64. No Rust toolchain or install script. See the
[repository](https://github.com/kodatahq/xle) for the full API.
