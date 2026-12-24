# Rule-by-rule comparison with LanguageTool (es, en)

The reference is the daily snapshot `6.9-SNAPSHOT` of 2026-12-21. LanguageTool keeps only the last days of snapshots, so keep the zip (see the root README.md).

Needs Java and about 2 GB of disk. Run from the repository root.

```bash
mkdir -p target/parity target/snapref/dist storage
unzip -q data/lt/LanguageTool-20261221-snapshot.zip -d target/snapref/dist
LT="$PWD/target/snapref/dist/LanguageTool-6.9-SNAPSHOT"

# 1. rules and dictionaries, step by step instead of with build_data.py, to keep the compiler's log
cargo build --release --features corylus-grammar/compile,corylus-grammar/bin
target/venv/bin/python build/make_build_dirs.py --lt_dir "$LT" --out_root data/lt69
for l in en es; do
  RUST_LOG=info target/release/compile --build-dir data/lt69/$l --tokenizer-out storage/${l}_tokenizer.bin \
    --rules-out storage/${l}_rules.bin 2> target/parity/compile-$l.log
done

# 2. rule lists (the LanguageTool code is es / en-US, corylus-grammar's is es / en)
CP="$LT/languagetool-server.jar:$LT/libs/*:$LT"
for l in es:es en:en-US; do
  java -cp "$CP" build/parity/LtHarness.java inventory ${l#*:} > target/parity/lt-${l%:*}.jsonl
  target/release/check_server --dump-rules storage/${l%:*}_rules.bin ${l%:*} > target/parity/corylus-grammar-${l%:*}.json
  python3 build/parity/join.py target/parity/lt-${l%:*}.jsonl target/parity/corylus-grammar-${l%:*}.json \
    target/parity/compile-${l%:*}.log > target/parity/join-${l%:*}.jsonl 2> target/parity/extra-${l%:*}.txt
done

# 3. compare
for l in es en; do
  python3 build/parity/compare.py $l "$LT" target/parity/join-$l.jsonl       # each rule alone
  python3 build/parity/default_mode.py $l "$LT" target/parity/join-$l.jsonl  # default settings
done

# only the rules that did not match last time (seconds); writes target/parity/partial-raw-<lang>.jsonl
python3 build/parity/compare.py es "$LT" target/parity/join-es.jsonl --failing

# checks of the tool itself
python3 build/parity/test_parity.py
```

A change that must not alter the output (speed, memory) does not need LanguageTool: run `scripts/dev/memory.sh` with the
`check_server` of before and the new one on a text of your own, and compare the checksums.

Two more comparisons, of the shipped program with its `.cgd` files:

```bash
# with nlprule 04baf06: its check_server and its storage directory
python3 build/parity/previous.py es ../nlprule/target/release/check_server ../nlprule/storage
# matches on correct prose, without spelling: words per book, and the books
python3 build/parity/prose.py es "$LT" 10000 book1.txt book2.txt
```

The answers of the LanguageTool server are kept in `target/parity/lt-cache.sqlite` (per release, language and text),
so only the first run with a release asks for them. Delete the file to ask again.

`results-<lang>.tsv` has one line per LanguageTool rule, `default-<lang>.tsv` the default-settings differences (only one engine, or other replacements). Both outputs for every sentence are in `target/parity/raw-<lang>.jsonl`.
The committed `.tsv` files are the last run of the source repository, with its `PROPIA_` rules active: they hid some
LanguageTool matches, so `default-<lang>.tsv` is slightly out of date until the comparison is run again.
The Spanish rules of this project (`CORYLUS_*`) and `GUION_LARGO`, which LanguageTool runs only in picky mode, come out as `only corylus-grammar`.
