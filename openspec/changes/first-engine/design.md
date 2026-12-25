# Design

## Context

See proposal.md for the why. Measured on a Mac with Apple M4, 24 GB, macOS 27.2, release build
with LTO and `opt-level = "s"`, as in Corylus; numbers from the study's update section
(`estudio-gramatica-corylus.md`, 2026-12-23). The rule engine is nlprule's `Rules` and `Tokenizer`
from the fork corylus-grammar-ruler at 04baf06, which is Rust, `Send + Sync`, and parallel with rayon.

## Goals / Non-Goals

**Goals:** a Rust program that Corylus can build against from this document alone; a protocol that
the Corylus client implements without talking to the engine author; memory returned to the system
when the process exits.

**Non-goals:** a second protocol version, streaming answers, a cache, any setting file.

## Decisions

**1. A separate program, stdin and stdout only.** Reason: LGPL separation; memory is returned at
exit (the study measured 52 to 73 MB left inside a process after its language is freed); Corylus can
cut a check by killing the process; a crash does not take the editor down.

**2. One language per process, chosen by the data file.** `corylus-grammar --data es.cgd` loads one
language. A request for another language gets `wrong_language`. Reason: Corylus restarts the process
for a language change, so memory always comes back; a silent switch would keep the freed memory.

**3. Language and data are checked twice.** The hello line names the language; each request names
it again. Reason: a wrong pairing fails loudly with a code, not as an answer checked with the wrong rules.

**4. One answer per request; one request at a time from the client.** The engine answers in order;
the client waits for each answer. Reason: no ids to match out of order, and a kill loses one request only.

**5. Time limit inside every stage.** The engine asks the clock while it splits, tags, chunks and
disambiguates the text, before each rule, and at every 64th token inside a rule. It answers with the
matches found and `complete: false`. Reason: on 30,000 characters without punctuation the
disambiguation alone takes up to 3 s, and on repeated signs a single rule or the splitting takes
longer still. A text whose sentences are not all read by the limit gets no matches, because the rules
on the whole text need them all. A rule that is cut gives no matches: without its antipatterns they
could be false. A regex match sees 4096 bytes after its start at least and 8192 at most, because
Oniguruma cannot be stopped inside one search: a longer pair of parentheses can be split into
sentences. One search over several kilobytes also has a lower step limit, because it cannot ask the
time: when it reaches it, the engine tries the starts one by one and asks the clock before each. The
longest delay past the limit went from 840 ms to 36 ms (Mac, 36 texts of repeated signs, limits from 1
to 400 ms), and the matches did not change. A match that reaches its own step limit from one start
counts as no match there and the answer still says `complete`: it did not happen in the 36,210 parity sentences nor in 144,184 words of novels, only in
texts such as 18,000 opening parentheses. Alternative rejected: kill only, which loses the matches
already found.

The sentences of a text are checked at the same time, one per thread; the rules of one sentence share
the free threads. Reason: disambiguation changes the sentence rule by rule, and sharing out that work
took longer than doing it. Measured on paragraphs of 800 to 1,000 characters of two novels:

| | Median | 95th percentile | Maximum |
|---|---:|---:|---:|
| es | 8 ms | 13 ms | 31 ms |
| en | 15 ms | 20 ms | 42 ms |

**6. Spelling and variant rules.** The engine has no spelling rules. A request with `variant` runs two
sets of rules for that request only:

- `en-US`: the rules that LanguageTool runs for American English only (`text_rules::is_american`).
- `en-US` and `en-GB`: `EN_US_VARIANT` and `EN_GB_VARIANT`, which flag a word of the other variant.
  They read LanguageTool's list `en-US-GB.txt`. A word that both variants accept, such as
  "organize", is not flagged with `en-GB`: `en-US-only.txt` lists the American forms that
  LanguageTool's British dictionary lacks.

LanguageTool's own rules for British English are not in the data. Reason: the decision of the owner
(both variants accepted unless one is asked for) and the study's false alerts (7 on 583 words of
correct English, 14 on 116 British words, most from spelling and variant rules).

**7. Positions in UTF-16.** The engine converts its byte offsets to UTF-16 code units of the text as
received. Reason: the editor indexes JavaScript strings, which are UTF-16.

**8. Matches sorted** by `start`, then `end`, then `rule`. Reason: the same text always gives the same
bytes, which the parity tests need.

**9. Data file: one file per language with a JSON header line.** Layout in the "Data file" section
below. Reason: one download and one check per language instead of three files; the header rejects
other formats and languages with a clear error. Alternative rejected: reuse the nlprule `.bin`
files, which have no header, so a wrong file would load and fail later.

**10. `--version` for the installer.** The Corylus installer runs `corylus-grammar --version` before it
marks the module installed. Reason: it catches a program that does not speak the protocol Corylus
pins, before the editor uses it.

**11. No CI for releases.** Builds and tests run on the two target machines by hand before a release.
Reason: the team rule that releases are built locally. Tests run with `cargo test --release` on
each machine; `scripts/` holds the release package script.

**12. `check_server` is for the parity runs only.** It is built with the `compile` and `bin` features
and is not shipped. Reason: the parity tools in `build/parity/` read its output, which has more
fields than the protocol.

## Protocol

Protocol version **1**. The data format is **1**. Both are reported by `--version` and in the hello line.

### Start

    corylus-grammar --data <path to a .cgd file>
    corylus-grammar --version

- The only arguments are `--data <path>` or `--version`. Anything else: usage on stderr, exit 2,
  nothing on stdout.
- `--version` prints one line and exits 0 without reading stdin:

      corylus-grammar 0.2.3 protocol 1 format 1

- Without `--version`, the engine reads the data file (section "Data file"). On success it writes the
  hello line. On failure it writes one error line with `"id":null` and exits 2.

### Lines

- Every message is one line: a UTF-8 JSON object ending in LF (0x0A). The engine never writes a line
  break inside a message.
- Readers strip one trailing CR (0x0D) before parsing. Writers send LF only.
- An empty line (after the CR strip) is ignored and gets no answer.
- stderr carries log text for people. It never carries request or answer text. The client reads
  stderr to its end, so that the engine never waits, and drops it.

### Hello (engine to client)

    {"type":"hello","protocol":1,"engine":"0.2.3","format":1,"lang":"es","rules":"6.9-20261221"}

Sent once, after the data file loaded. The client waits up to 10 s for it.

### Request (client to engine)

    {"id":"12","lang":"es","text":"Los niños camina mal.","timeLimitMs":3000}
    {"id":"13","lang":"en","text":"The harbour is quiet.","timeLimitMs":3000,"variant":"en-US"}

| Field | Type | Rule |
|---|---|---|
| `id` | string | 1 to 64 bytes. Echoed in the answer. |
| `lang` | string | Must equal the `lang` of hello. Otherwise `wrong_language`. |
| `text` | string | Any text, may be empty. Line breaks and control characters are JSON escapes. Lone surrogates are invalid. |
| `timeLimitMs` | integer | Required. 100 to 30000. |
| `variant` | string | Optional. `en-US` or `en-GB`. Only with `lang` `en`; otherwise `bad_request`. Absent: both variants accepted. |

Unknown fields are ignored. Field names are case-sensitive.

### Result (engine to client)

    {"type":"result","id":"12","complete":true,"matches":[{"rule":"EXAMPLE/GROUP/1","category":"EXAMPLE","message":"Example message.","start":4,"end":10,"replacements":["niños"]}]}

    {"type":"result","id":"12","complete":false,"reason":"time_limit","matches":[]}

- `complete` is `true` when every rule ran before the limit. `reason` appears only when `complete` is `false`, and its only value is `time_limit`.
- Match fields: `rule` is the rule id as the engine gives it, `CATEGORY/GROUP/N` or without category; `category` is its first
  segment; `message` is the rule's message; `start` and `end` are UTF-16 code units from the start of
  `text`, `start` inclusive and `end` exclusive; `replacements` is an array of strings, possibly empty.
- Matches are sorted by `start`, then `end`, then `rule`.
- `category` is a LanguageTool category (`GRAMMAR`, `STYLE`, `TYPOS`) only for the rules of its XML
  files. A rule ported from Java or read from a word list has an id without category, such as
  `UPPERCASE_SENTENCE_START` or `ES_SIMPLE_REPLACE/...`: its `category` is that first segment.

### Error (engine to client)

    {"type":"error","id":"12","code":"wrong_language","message":"engine loaded es, request asked en"}
    {"type":"error","id":null,"code":"too_large","message":"request line longer than 1048576 bytes"}

| Code | When | Engine after it |
|---|---|---|
| `bad_request` | Not a JSON object; a field missing or of the wrong type; `id` out of range; `timeLimitMs` out of range; `variant` not allowed; invalid text. `id` is echoed when it can be read, otherwise null. | Keeps running |
| `too_large` | A request line over 1,048,576 bytes before its LF. `id` is null. | Keeps running; discards input to the next LF without storing it |
| `wrong_language` | `lang` differs from hello. | Keeps running |
| `internal` | A panic while checking. A stack overflow or a fault in a C library ends the process without this line. | Exits 3 after this line |
| `no_data` | Startup only: the data file cannot be opened. | Exits 2 |
| `bad_data` | Startup only: the data file fails a check in "Data file". | Exits 2 |

A client that reads an `error` with a `null` id while a request is in flight counts that request as
failed.

### Limits

| Item | Limit |
|---|---|
| Request line | 1,048,576 bytes, LF not counted |
| Answer line | The client accepts up to 16 MiB; longer is a protocol failure |
| `id` | 1 to 64 bytes |
| `timeLimitMs` | 100 to 30000 |
| Matches per answer | No limit |

### Shutdown

- The client closes stdin. The engine reads end of input, writes nothing more, and exits 0.
- A partial line at end of input (no LF) is discarded; exit 0.
- The client waits 2 s after closing stdin, then kills the process. Killing is safe: the engine writes
  no files and keeps no state.
- If the engine cannot write to stdout, it exits 1.
- When Corylus dies, its pipe closes and the engine reads end of input and exits. This is what keeps
  the engine from outliving Corylus.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | End of input, or `--version` |
| 1 | Writing to stdout failed |
| 2 | Usage error, `no_data` or `bad_data` |
| 3 | `internal` panic |

### Versions

- The protocol is one integer. An engine speaks exactly one protocol, and the Corylus build pins
  the one it speaks. Corylus refuses hello lines with any other `protocol`, and tells the writer to
  update the grammar module. There is no range negotiation.
- A change that alters the meaning of a field, makes a field required, or changes an error code's
  meaning is a new protocol number. Adding optional fields to answers is allowed in protocol 1, and
  clients ignore fields they do not know. A client treats an unknown error code as a failed request.
- The data `format` is separate and is in the hello line too. A new layout of the data file is a
  new format.

### Example session (engine lines start with `<`, client lines with `>`)

    < {"type":"hello","protocol":1,"engine":"0.2.3","format":1,"lang":"es","rules":"6.9-20261221"}
    > {"id":"1","lang":"es","text":"Hola.","timeLimitMs":3000}
    < {"type":"result","id":"1","complete":true,"matches":[]}
    > this is not json
    < {"type":"error","id":null,"code":"bad_request","message":"not a JSON object"}
    > {"id":"2","lang":"en","text":"Hi.","timeLimitMs":3000}
    < {"type":"error","id":"2","code":"wrong_language","message":"engine loaded es, request asked en"}
    > (stdin closed)
    (process exits 0)

## Data file

One file per language: `es.cgd` or `en.cgd`. Created by the build script in `build/`.

- **Header:** the first line of the file, a UTF-8 JSON object ending in LF, at most 4096 bytes
  including the LF:

      {"format":1,"language":"es","rules":"6.9-20261221","payloadBytes":118239076}

  - `format`: integer, must be `1`.
  - `language`: `es` or `en`.
  - `rules`: string of 1 to 64 characters: the version and the date of the LanguageTool snapshot,
    `<version>-<YYYYMMDD>`. Not the build date, which would make two builds of one zip differ.
  - `payloadBytes`: integer: the number of bytes after the LF.
  - Other keys are ignored.
- **Payload:** three values as bincode 1.3 writes them with `serialize_into`, one after the other
  with nothing between them: a `String` with the speller options (the argument of `Rules::set_lang`),
  the `Rules` and the `Tokenizer`. The file ends there. The engine maps it read-only.
- **Spelling:** the payload has no spelling rules. It keeps the dictionary and its options, because
  grammar rules use them too: `rule/filter_java.rs` to choose suggestions, `EN_COMPOUNDS` to discard
  words that do not exist.

Load checks, in order; the first failure is `bad_data` (or `no_data` when the file cannot be opened):

1. The header line exists within 4096 bytes and parses as an object.
2. `format` is 1; `language` is `es` or `en`; `rules` is 1 to 64 characters.
3. The payload has `payloadBytes` bytes.
4. The whole payload decodes.

There is no checksum: a changed byte that still decodes is not noticed. Corylus checks the SHA-256 of
the file when it installs it.

Messages name the failed check, for example `format 2 not supported; this engine reads format 1`,
`language fr not supported`, `data truncated or damaged`.

The file must not change while an engine has it open. Corylus and the build replace files by renaming
a new file over the old one, never by writing in place. (On Windows a file held open cannot be replaced,
so Corylus stops the engine first.)

## Risks / Trade-offs

- [A rule runs longer than the time limit margin] → measured in E5; the check moves inside the matcher if needed.
- [Windows build fails on a C dependency (Oniguruma)] → E8 builds on Windows with the MSVC toolchain before any release.
- [LanguageTool snapshots change and the rule list moves] → each snapshot needs a rebuild and the parity run of E7; the zip of the snapshot is kept with the release (licensing).
- [A data file changed in place kills the engine (mapped file)] → rename-only rule above; Corylus stops the engine before replacing files.
- [Parity drops by the removed rules] → expected; E7 checks that the differences consist only of removed rule ids.
- [Windows antivirus or SmartScreen warns about the downloaded program] → not measured here; owner check.

## Migration Plan

None. The repository is new. Corylus gets the engine through its module (`own-grammar-engine`).

## Open Questions

- **Owner: Ludo.** Accept LGPL 2.1 or later for the whole program and data, with the source offered
  (licensing). Blocks the public release only.
- **Owner: Ludo.** The [Abogado] points of the study: the separation as a separate program (mere
  aggregation); the GPL origin of part of the English rules from After the Deadline, which would block
  English data only; the licence of a third party's commits (branch `pr-92` in the nlprule history); the
  separation of `PROPIA_` rules. Blocks the public release only.
- **Owner: Ludo.** Keep or give up the 14 `PROPIA_` rules. Not needed for this change.
