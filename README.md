# corylus-grammar

Spanish and English grammar and style checker for the Corylus app, without spelling. It runs LanguageTool's XML rules,
Rust ports of its Java rules and its own Spanish rules for fiction, without Java or a network connection.

## Build the programs

You need Rust.

```bash
cargo build --release --features corylus-grammar/compile,corylus-grammar/bin
```

## Build the data files

The compiled rules and dictionaries are not in git. You also need Python 3.11 or later, Java 11 or later and about 2 GB of disk.

The sources are `build/es-fiction.xml`, this project's own Spanish rules, and one file to download: the LanguageTool
snapshot `6.9-SNAPSHOT` (2026-12-21 18:47:07 +0100, commit `375f480`):

| | |
|---|---|
| File | `LanguageTool-20261221-snapshot.zip`, 262,517,587 bytes |
| SHA-256 | `08a8701e96d09262a59a8d786f19282fd1c32895c051f0d23b5c3a9e7e9dbeca` |
| Address | <https://internal1.languagetool.org/snapshots/LanguageTool-20261221-snapshot.zip> |

LanguageTool deletes its snapshots after some days, and no other file gives the same data. **Keep the zip as it is**, not
unpacked: the build needs it, and it is part of the source that has to be offered with the data files. Pending, owner
Ludo: decide where it is stored. If the address no longer works, ask him for the copy.

```bash
mkdir -p data/lt
curl --fail -o data/lt/LanguageTool-20261221-snapshot.zip \
  https://internal1.languagetool.org/snapshots/LanguageTool-20261221-snapshot.zip

python3 -m venv target/venv
target/venv/bin/pip install -r build/requirements.txt
target/venv/bin/python build/build_data.py --zip data/lt/LanguageTool-20261221-snapshot.zip
```

It checks the SHA-256 of the zip, writes to `storage/` and prints the SHA-256 of `es.cgd` and `en.cgd`. Two builds give
the same bytes. If it fails, `storage/` stays as it was. `RAYON_NUM_THREADS` and `CARGO_BUILD_JOBS` limit the cores it uses.

`es.cgd` and `en.cgd` are the files to distribute. Their format is in `openspec/changes/first-engine/design.md`, "Data
file". The `.bin` and `_speller_meta.txt` files hold the same data in parts, for the tests and the programs below.

`corylus-grammar`, the program that Corylus runs, needs no feature: `cargo build --release`. It reads one JSON object per
line; the format is in `design.md`, "Protocol":

```bash
echo '{"id":"1","lang":"es","text":"No se quien eres.","timeLimitMs":3000}' | target/release/corylus-grammar --data storage/es.cgd
```

To see byte offsets, one text per line:

```bash
echo "La casa es muy bonita, pero no se quien eres." | \
  target/release/check_server storage/es_tokenizer.bin storage/es_rules.bin es
# {"hits":[["SE",31,33,["sé"]]],"i":0,"messages":["Si es del v. 'saber' o 'ser' se escribe con tilde."],"text":"La casa es muy bonita, pero no se quien eres."}
```

## Use it from Rust

```rust
use corylus_grammar::{Rules, Tokenizer};

let tokenizer = Tokenizer::with_lang("storage/en_tokenizer.bin", "en")?;
let rules = Rules::with_lang("storage/en_rules.bin", "en")?;
for s in rules.suggest("She was not been here since Monday.", &tokenizer) {
    println!("{:?} {:?} {}", s.span().char(), s.replacements(), s.source());
}
```

- Set the language in the tokenizer and in the rules: the data files do not keep it.
- Keep `<lang>_speller_meta.txt` next to the rules.

## Directories

| | |
|---|---|
| `corylus-grammar/` | library, rule compiler and command-line programs |
| `build/` | scripts that read LanguageTool's data, and the comparison with LanguageTool (`parity/`) |
| `scripts/dev/check.sh` | build and tests |
| `scripts/dev/memory.sh` | memory, time and output checksum of a `check_server` (macOS) |

## Licences

The program and the data files are GPL-3.0-only ([`LICENSE`](LICENSE)): LanguageTool, under the LGPL, allows it, and some
of its English rules come from a GPL project. [`NOTICE`](NOTICE) says which part had which licence, and [`THIRD-PARTY.md`](THIRD-PARTY.md) lists the sources of the data.
