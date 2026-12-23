# corylus-grammar

Spanish and English grammar, spelling and style checker for the Corylus app. It runs LanguageTool's XML rules and
Rust ports of its Java rules, without Java or a network connection.

## Build the programs

You need Rust.

```bash
cargo build --release --features corylus-grammar/compile,corylus-grammar/bin
```

## Build the data files

The compiled rules and dictionaries are not in git. You also need Python 3, Java 11 or later and about 2 GB of disk.

The source is the LanguageTool snapshot `6.9-SNAPSHOT` (2026-12-21 18:47:07 +0100, commit `375f480`), archive
`LanguageTool-20261221-snapshot.zip`, SHA-256
`08a8701e96d09262a59a8d786f19282fd1c32895c051f0d23b5c3a9e7e9dbeca`. LanguageTool deletes its snapshots after some
days: keep the zip. It is part of the source that has to be offered with the data files.

```bash
# 1. LanguageTool
mkdir -p target/snapref/dl target/snapref/dist
curl --fail -o target/snapref/dl/snapshot.zip https://internal1.languagetool.org/snapshots/LanguageTool-20261221-snapshot.zip
shasum -a 256 target/snapref/dl/snapshot.zip
unzip -q target/snapref/dl/snapshot.zip -d target/snapref/dist
LT="$PWD/target/snapref/dist/LanguageTool-6.9-SNAPSHOT"

# 2. rules and dictionaries, in the format the compiler reads
python3 -m venv target/venv
target/venv/bin/pip install -r build/requirements.txt
target/venv/bin/python build/make_build_dirs.py --lt_dir "$LT" --out_root data/lt69

# 3. data files
mkdir -p storage
for l in en es; do
  target/release/compile --build-dir data/lt69/$l \
    --tokenizer-out storage/${l}_tokenizer.bin --rules-out storage/${l}_rules.bin
done
```

`make_build_dirs.py` skips a language whose directory already exists: delete `data/lt69` to build it again.

Try them, one text per line:

```bash
echo "La casa es muy bonita, pero no se quien eres." | \
  target/release/check_server storage/es_tokenizer.bin storage/es_rules.bin es
# {"hits":[["SE",31,33,["sé"]]],"i":0,"messages":["Si es del v. 'saber' o 'ser' se escribe con tilde."],"text":"La casa es muy bonita, pero no se quien eres."}
```

The two numbers are byte offsets.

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
- Keep `<lang>_speller_meta.txt`, which `compile` writes, next to the rules.

## Directories

| | |
|---|---|
| `corylus-grammar/` | library, rule compiler and command-line programs |
| `build/` | scripts that read LanguageTool's data, and the comparison with LanguageTool (`parity/`) |
| `scripts/dev/check.sh` | build and tests |
| `scripts/dev/memory.sh` | memory, time and output checksum of a `check_server` (macOS) |

## Licences

The crate is LGPL-2.1-or-later because parts are translated from LanguageTool. [`NOTICE`](NOTICE) says which part has
which licence and where it comes from.
