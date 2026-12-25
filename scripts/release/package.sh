#!/usr/bin/env bash
# Builds the program for this machine, tests it and packs it with the data files and the licences.
# Also leaves in target/package/release the files to publish: the program under the name of its platform, which Corylus
# downloads, the data files compressed and the licences. Prints the SHA-256 of each. Publishes nothing.
# Usage: scripts/release/package.sh   (macOS on Apple silicon, or Windows with Git Bash)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target=aarch64-apple-darwin exe= ;;
  MINGW*-x86_64 | MSYS*-x86_64) target=x86_64-pc-windows-msvc exe=.exe ;;
  *) echo "package: not a release machine: $(uname -sm)" >&2; exit 1 ;;
esac
licences=(LICENSE LICENSE-LGPL LICENSE-MIT LICENSE-APACHE NOTICE THIRD-PARTY.md)
data=(storage/es.cgd storage/en.cgd)
for file in "${licences[@]}" "${data[@]}"; do
  [ -s "$file" ] || { echo "package: $file is missing" >&2; exit 1; }
done
# the source offered with the program is this commit
[ -z "$(git status --porcelain)" ] || { echo "package: commit the changes first" >&2; exit 1; }

# as in the shipped build: no feature on the command line
tree=$(cargo tree --locked -p corylus-grammar --target "$target" -e normal,features -f '{p} [{f}]' --prefix none)
if grep -E '^corylus-grammar .*\[.*\b(compile|bin)\b' <<<"$tree"; then
  echo "package: a feature of the build tools is on" >&2; exit 1
fi
if grep -E '^(tokio|hyper|reqwest|jni|pyo3) ' <<<"$tree"; then
  echo "package: a crate that must not be shipped" >&2; exit 1
fi

# the program names the source files of its crates: without the folder of who builds it
home=$HOME
if [ -n "$exe" ]; then home=$(cygpath -w "$HOME"); fi
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$home=home"

cargo test --release --locked --target "$target" --features corylus-grammar/compile,corylus-grammar/bin
# last, because the tests build the same file with their features
cargo build --release --locked --target "$target" -p corylus-grammar --bin corylus-grammar

version=$(sed -n 's/^version = "\(.*\)"/\1/p' corylus-grammar/Cargo.toml | head -1)
name=corylus-grammar-$version-$target
out=target/package
rm -rf "$out"
mkdir -p "$out/$name"
program=$out/$name/corylus-grammar$exe
cp "target/$target/release/corylus-grammar$exe" "$program"
cp "${licences[@]}" "${data[@]}" "$out/$name/"
if [ -z "$exe" ]; then
  codesign --force --sign - "$program"
  codesign --verify "$program"
fi
if grep -a -q -F "$home" "$program"; then echo "package: the program names $home" >&2; exit 1; fi
size=$(wc -c <"$program")
[ "$size" -le 8000000 ] || { echo "package: the program has $size bytes, over 8 MB" >&2; exit 1; }
[ "$("$program" --version)" = "corylus-grammar $version protocol 1 format 1" ]

# bsdtar, which Windows has too, writes a zip by the name
if [ -z "$exe" ]; then tar=/usr/bin/tar; else tar=/c/Windows/System32/tar.exe; fi
(cd "$out" && "$tar" -a -cf "$name.zip" "$name")
sha() { if [ -z "$exe" ]; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
(cd "$out" && sha "$name/corylus-grammar$exe" "$name/es.cgd" "$name/en.cgd" "$name.zip")

release=$out/release
mkdir "$release"
cp "$program" "$release/$name$exe"
for file in "${data[@]}"; do gzip -9 -n -c "$file" >"$release/$(basename "$file").gz"; done
cp "$out/$name.zip" "${licences[@]}" "$release/"
(cd "$release" && sha "$name$exe" ./*.gz)
