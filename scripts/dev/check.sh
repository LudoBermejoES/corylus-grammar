#!/usr/bin/env bash
# Build (warnings listed), unit, integration and doc tests, and the parity self-checks.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
F=corylus-grammar/compile,corylus-grammar/bin

cargo build --features "$F" --all-targets
cargo build -p corylus-grammar   # code behind compile/bin must not leak into the default build
cargo test --features "$F" --lib --bins
# the integration tests read storage/, which is not in git
if [ -f storage/en_tokenizer.bin ] && [ -f storage/en_rules.bin ] && [ -f storage/es_rules.bin ]; then
  cargo test --features "$F" --test tests --test data_file --test protocol --no-fail-fast
else
  echo "check: SKIPPED integration tests: build the data files first (README.md)" >&2
fi
cargo test --features "$F" --doc
python3 -B build/parity/test_parity.py
echo "check: ok" >&2
