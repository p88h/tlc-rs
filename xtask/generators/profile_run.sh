#!/bin/bash
set -euo pipefail
BIN=${TLCRS_BIN:-target/release/tlc-rs}
SPECS=${TLCRS_SPECS:-benchmark/validated-examples-campaign/examples/specifications}
OUT=${TLCRS_PROF_OUT:-/tmp/prof}
name=$1; dir=$2; cfg=$3; mod=$4; skip=$5; dur=$6
root=$(pwd)
mkdir -p "$OUT"
cd "$SPECS/$dir"
"$root/$BIN" -workers 4 -fp 0 -seed 1 -config "$cfg" "$mod" >"$OUT/$name.out" 2>&1 &
pid=$!
sleep "$skip"
sample "$pid" "$dur" -file "$OUT/$name.sample.txt" >/dev/null 2>&1
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true
echo "$name done"
