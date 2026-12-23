#!/usr/bin/env bash
# Memory, time and output checksum of a check_server binary over a corpus (macOS only: uses `footprint`).
# Usage: scripts/dev/memory.sh <check_server> <lang> <corpus.txt> [storage dir]
# To compare two versions, run it with each binary: the checksums must be equal.
set -euo pipefail
bin=$1 lang=$2 corpus=$3 storage=${4:-$(git rev-parse --show-toplevel)/storage}
tmp=$(mktemp -d); pid=
trap '[ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
mkfifo "$tmp/in"
CORYLUS_GRAMMAR_FULL_ID=1 "$bin" "$storage/${lang}_tokenizer.bin" "$storage/${lang}_rules.bin" "$lang" <"$tmp/in" >"$tmp/out" 2>/dev/null &
pid=$!
exec 9>"$tmp/in"
size() { footprint "$pid" | sed -n 's/.*Footprint: \([0-9.]* [KMG]B\).*/\1/p' | head -1; }
# the first answer shows that loading has finished
wait_lines() { until [ "$(wc -l <"$tmp/out")" -ge "$1" ]; do kill -0 "$pid"; sleep 0.1; done; }
echo "" >&9; wait_lines 1
loaded=$(size)
n=$(wc -l <"$corpus")
start=$(python3 -c 'import time; print(time.time())')
cat "$corpus" >&9; wait_lines $((n + 1))
secs=$(python3 -c "import time; print(round(time.time() - $start, 1))")
echo "$lang loaded=$loaded after=$(size) lines=$n seconds=$secs md5=$(md5 -q "$tmp/out")"
