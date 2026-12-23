# First engine: corylus-grammar for Spanish and English

## Why

LanguageTool needs Java, a local HTTP server and about 294 MB to download. The nlprule fork
corylus-grammar-ruler (commit 04baf06) reports the same errors on the study's texts, uses 48 MB
(es) and 111 MB (en) of memory after use, and loads in 0.2 s and 0.15 s. It needs a separate
program, one small data file per language, and licence work before it can be published.

## What Changes

- New program `corylus-grammar`: one JSON line per request and per answer over stdin and stdout.
  No HTTP, no port.
- One data file per language, `es.cgd` and `en.cgd`, with a header: format, language, rules version.
- Spanish and English only. Other languages, Hunspell, the Java bridge, the HTTP service and the
  Python bindings are not imported.
- Spelling rules are left out. English variant rules are off unless the request names a variant.
- Positions in UTF-16 code units. Each match carries rule id, category, message and replacements.
- Each request has a time limit. An answer that reaches it holds the matches found and says it is
  incomplete.
- The licence files are restored; the word list of wordfreq (CC BY-SA) is removed; the `PROPIA_`
  rules are not imported.

## Non-goals

- Spelling checks. Hunspell in Corylus does them.
- Integration into Corylus. That is `own-grammar-engine` in the Corylus repository.
- A public release. It waits for the licence gate: LGPL accepted and the [Abogado] points answered.
- Writing tools, configuration files and options for later.
- The 14 `PROPIA_` rules, and any second rules file.
- Retiring LanguageTool from Corylus `main`.
- `check_server`: it stays in nlprule for parity runs.
- Mobile.

## Capabilities

### New Capabilities

- `checking`: what the engine reports for Spanish and English text.
- `protocol`: the lines exchanged with Corylus, start, errors, limits, shutdown and versions.
- `data-files`: the per-language data file, its header, its build and its refusal.
- `memory-use`: memory, load time and speed limits, measured on the same machine.
- `build-targets`: the platforms the release is built for, and what the binary must not contain.
- `licensing`: licence texts, notices, the source offer and the release gate.

### Modified Capabilities

None. The repository is new.

## Impact

New repository `corylus-grammar`: `corylus-grammar-ruler/` (imported from nlprule at 04baf06 and cut
down), `build/` (data build, Spanish and English only), `scripts/` (measurements and the release
package), and the licence files.

Existing nlprule rule binaries (`*_rules.bin`, `*_tokenizer.bin`, `*_speller_meta.txt`) are not
valid input. The new engine reads only `.cgd` files, so the change does not reuse them; both
languages are rebuilt from the LanguageTool snapshot.
