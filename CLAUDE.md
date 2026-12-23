# corylus-grammar

Spanish and English grammar checker for the Corylus app: LanguageTool's rules run from Rust, without Java. The
project tracks its tasks in Corylus, not here. Specs are in `openspec/`.

- Build: `cargo build --release --features corylus-grammar/compile,corylus-grammar/bin`. Data files: see README.md.
- Test: `scripts/dev/check.sh`. The integration tests need `storage/`; without it they are skipped, so say so.
- Compare: a change that must not alter the alerts is checked by running `scripts/dev/memory.sh` with the
  `check_server` of before and the new one on the same text: equal checksums. Against LanguageTool:
  `build/parity/README.md`.
- Data files (`*.cgd`, `*.bin`) are mapped by the running processes: replace them by renaming a new file over the old one,
  never overwrite them in place.
- Do not run `cargo fmt` over whole files: the code is not formatted and the diff would hide the change.
