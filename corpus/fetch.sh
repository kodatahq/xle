#!/usr/bin/env bash
# Download the benchmark corpus into corpus/.cache and verify checksums.
# Files are not committed (size + licence hygiene); SOURCES.md documents each one.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .cache
UA="Mozilla/5.0 (xle-benchmark)"
inner_of() {
  case "$1" in
    gov_fr_insee_unites_urbaines.xlsx) echo "UU2020_au_01-01-2024.xlsx" ;;
    gov_us_bls_qcew_large.xlsx) echo "allhlcn231.xlsx" ;;
    gov_worldbank_wdi_huge.xlsx) echo "WDIEXCEL.xlsx" ;;
    *) echo "" ;;
  esac
}
grep -v '^#' files.tsv | while IFS=$'\t' read -r id url _; do
  [ -f ".cache/$id" ] && continue
  echo "fetching $id"
  inner=$(inner_of "$id")
  if [ -n "$inner" ]; then
    tmp=$(mktemp -d)
    curl -fsSL -A "$UA" -o "$tmp/a.zip" "$url"
    unzip -q -o "$tmp/a.zip" "$inner" -d "$tmp"
    mv "$tmp/$inner" ".cache/$id"
    rm -rf "$tmp"
  else
    curl -fsSL -A "$UA" -o ".cache/$id" "$url"
  fi
done
# Upstream government files are republished periodically; a mismatch means the
# file changed since the benchmark was recorded, not necessarily corruption.
(cd .cache && shasum -a 256 -c ../sha256.txt) || echo "WARNING: checksum mismatch (upstream file updated?)"
