#!/usr/bin/env bash
# Download the public benchmarks used by the agent eval into bench/agent/.cache
# (git-ignored: licences and size). Pinned revisions + checksums.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .cache
# SpreadsheetBench Verified (400 tasks), CC-BY-SA-4.0, HF dataset KAKA22/SpreadsheetBench
SSB_REV=ab0b742b0fc95b946f212d80ac7771b5531272e4
SSB_SHA=10ef893dd29cb13ab97143ea787e68cdc9574a13873ab9a54e50b31dc03fc949
if [ ! -d .cache/ssbv ]; then
  curl -fsSL -o .cache/ssbv.tgz "https://huggingface.co/datasets/KAKA22/SpreadsheetBench/resolve/$SSB_REV/spreadsheetbench_verified_400.tar.gz"
  echo "$SSB_SHA  .cache/ssbv.tgz" | shasum -a 256 -c -
  mkdir -p .cache/ssbv && tar xzf .cache/ssbv.tgz -C .cache/ssbv --strip-components 1 && rm .cache/ssbv.tgz
fi
# SpreadsheetBench upstream code (evaluation + inference prompts), run UNMODIFIED by the official-style
# run (bench `ssbvo`, ssbo_score.py, docs/ssb-v1-official.md). Not vendored: fetched at a pinned commit.
SSBO_REV=49b73a94775fb489063f60ca1865e3a650079a79
if [ ! -d .cache/ssb-official ]; then
  git clone -q https://github.com/RUCKBReasoning/SpreadsheetBench.git .cache/ssb-official
  git -C .cache/ssb-official checkout -q "$SSBO_REV"
fi
# The upstream checker's Python: openpyxl 3.1.3 as upstream's requirements.txt pins (+ its imports).
if [ ! -x .cache/official/bin/python ]; then
  uv venv -q .cache/official --python 3.12
  uv pip install -q --python .cache/official/bin/python openpyxl==3.1.3 numpy tqdm
fi
# Tickmark (35 financial-model cases + grader), MIT, github.com/kostas-antiup/Tickmark
TM_REV=3aba5cfdc33a3bab9bbcb53eaa8b0a6f35e9eedd
if [ ! -d .cache/tickmark ]; then
  git clone -q https://github.com/kostas-antiup/Tickmark.git .cache/tickmark
  git -C .cache/tickmark checkout -q "$TM_REV"
  (cd .cache/tickmark && uv sync -q --extra audit)
fi
# SpreadsheetBench 2 (321 tasks; 297 scored, Visualization needs a paid VLM judge), MIT, HF KAKA22/SpreadsheetBench-v2
SSB2_REV=5a2215ed4121945ab09d8723df2995602090b042
SSB2_SHA=52699c974c30aced7125f3d12cdaabbbcbba8db804373d7397a5d3bdf68e5b3e
if [ ! -d .cache/ssb2 ]; then
  curl -fsSL -o .cache/ssb2.zip "https://huggingface.co/datasets/KAKA22/SpreadsheetBench-v2/resolve/$SSB2_REV/spreadsheetbench-v2-09-10.zip"
  echo "$SSB2_SHA  .cache/ssb2.zip" | shasum -a 256 -c -
  mkdir -p .cache/ssb2 && (cd .cache/ssb2 && unzip -q ../ssb2.zip) && rm .cache/ssb2.zip
fi
# Arm A toolbox: the Python stack Claude reaches for by default.
if [ ! -x .cache/arm-a/bin/python ]; then
  uv venv -q .cache/arm-a --python 3.14
  uv pip install -q --python .cache/arm-a/bin/python openpyxl==3.1.5 pandas==2.3.3 xlrd
fi
# Harness's own Python (scoring reads values with openpyxl, like the upstream checker).
if [ ! -x .cache/harness/bin/python ]; then
  uv venv -q .cache/harness --python 3.14
  uv pip install -q --python .cache/harness/bin/python openpyxl==3.1.5
fi
# Arm B toolbox: the xle CLI only.
(cd ../.. && cargo build -q --release -p xle-agent)
mkdir -p .cache/arm-b-bin && ln -sf "$(cd ../.. && pwd)/target/release/xle" .cache/arm-b-bin/xle
# Arms C/D/E: other open-source Excel tools agents use (all MIT; licences read before install).
# C: haris-musa/excel-mcp-server (PyPI), MCP stdio.
if [ ! -x .cache/mcp-haris/bin/excel-mcp-server ]; then
  uv venv -q .cache/mcp-haris --python 3.14
  uv pip install -q --python .cache/mcp-haris/bin/python excel-mcp-server==2.3.8
fi
# D: negokaz/excel-mcp-server (npm package that ships Go binaries), MCP stdio.
if [ ! -d .cache/mcp-negokaz/node_modules/@negokaz/excel-mcp-server ]; then
  mkdir -p .cache/mcp-negokaz && (cd .cache/mcp-negokaz && npm init -y >/dev/null && npm i -s --ignore-scripts @negokaz/excel-mcp-server@0.12.0)
fi
# E: Node.js + exceljs. The arm's PATH holds only this `node`; exceljs comes from NODE_PATH.
if [ ! -d .cache/arm-exceljs/node_modules/exceljs ]; then
  mkdir -p .cache/arm-exceljs && (cd .cache/arm-exceljs && npm init -y >/dev/null && npm i -s --ignore-scripts exceljs@4.4.0)
fi
mkdir -p .cache/arm-exceljs/bin && ln -sf "$(command -v node)" .cache/arm-exceljs/bin/node
echo ok
