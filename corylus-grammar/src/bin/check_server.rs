//! Runs the rule set over sentences read from stdin (one per line) and
//! prints one JSON object per line: the rule IDs and spans that fired.
//! Used by the HTTP service and by `build/parity/` to compare against
//! LanguageTool.
//!
//! With `CORYLUS_GRAMMAR_LEVELS=1` each line starts with `default<tab>` or
//! `picky<tab>` and is checked at that level, so one process answers both.

use corylus_grammar::{Rules, Tokenizer};
use std::io::{self, BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `--dump-rules <rules.bin> [lang]`: inventory of loaded rules for the
    // coverage audit tool; prints one JSON object and exits.
    if args.get(1).map_or(false, |a| a == "--dump-rules") {
        let rules = match args.get(3) {
            Some(lang) => Rules::with_lang(&args[2], lang).unwrap(),
            None => Rules::new(&args[2]).unwrap(),
        };
        serde_json::ser::to_writer(io::stdout(), &rules.dump_rules()).unwrap();
        println!();
        return;
    }
    // optional third argument: the language code
    let tokenizer = match args.get(3) {
        Some(lang) => Tokenizer::with_lang(&args[1], lang).unwrap(),
        None => Tokenizer::new(&args[1]).unwrap(),
    };
    let mut rules = match args.get(3) {
        Some(lang) => Rules::with_lang(&args[2], lang).unwrap(),
        None => Rules::new(&args[2]).unwrap(),
    };
    rules.discard_examples();
    // optional CORYLUS_GRAMMAR_ENABLE="CAT/GROUP/N,..." env var: explicitly
    // activate `default="off"` rules for probe testing (task-3)
    let enable = std::env::var("CORYLUS_GRAMMAR_ENABLE").unwrap_or_default();
    let selectors: Vec<(&str, corylus_grammar::rule::id::Selector)> = enable
        .split(',')
        .filter(|x| !x.is_empty())
        .map(|part| (part, core::convert::TryInto::try_into(part).unwrap()))
        .collect();
    for (part, selector) in &selectors {
        let n = rules.set_enabled_matching(selector, true);
        eprintln!("enabled {n} rules for selector {part}");
    }

    // optional CORYLUS_GRAMMAR_PICKY=1: activate `tags="picky"` rules (LT
    // level=picky) for every line. The HTTP front-end uses LEVELS instead.
    let mut picky = std::env::var("CORYLUS_GRAMMAR_PICKY").map_or(false, |v| v == "1");
    if picky {
        let n = rules.set_picky_enabled(true);
        eprintln!("picky mode: enabled {n} rules");
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    // optional CORYLUS_GRAMMAR_FULL_ID=1: emit the full corylus-grammar source id
    // (CATEGORY/GROUP/N) instead of the LT-facing group id, so the HTTP
    // front-end can recover the rule category for LT-style responses
    let full_id = std::env::var("CORYLUS_GRAMMAR_FULL_ID").map_or(false, |v| v == "1");

    // optional CORYLUS_GRAMMAR_ONLY=1: each input line is "<full id>\t<text>" and only
    // that rule runs (see `Rules::suggest_only`)
    let only = std::env::var("CORYLUS_GRAMMAR_ONLY").map_or(false, |v| v == "1");

    // see the file header
    let levels = std::env::var("CORYLUS_GRAMMAR_LEVELS").map_or(false, |v| v == "1");

    for (i, line) in stdin.lock().lines().enumerate() {
        // a line break inside a text arrives as a vertical tab
        let line = line.unwrap().replace('\u{b}', "\n");
        let mut rest = line.as_str();
        if levels {
            let (level, after) = rest.split_once('\t').expect("expected <level>\\t<text>");
            rest = after;
            let wanted = match level {
                "default" => false,
                "picky" => true,
                _ => panic!("unknown level {:?}", level),
            };
            if wanted != picky {
                picky = wanted;
                rules.set_picky_enabled(picky);
                // turning picky off also turns off the picky rules that ENABLE asked for
                for (_, selector) in &selectors {
                    rules.set_enabled_matching(selector, true);
                }
            }
        }
        let (id, text) = if only {
            let (id, text) = rest.split_once('\t').expect("expected <id>\\t<text>");
            (Some(id), text)
        } else {
            (None, rest)
        };
        // (full_id, byte_start, byte_end, [replacement, ...]) — all
        // replacement alternatives so the HTTP front-end can emit one LT
        // replacement object per alternative
        let mut hits: Vec<(String, usize, usize, Vec<String>)> = Vec::new();
        let mut messages: Vec<String> = Vec::new();
        let suggestions = match id {
            Some(id) => rules.suggest_only(text, &tokenizer, id),
            None => rules.suggest(text, &tokenizer),
        };
        for suggestion in suggestions {
            // corylus-grammar id format: CATEGORY/RULE_OR_GROUP/N -> LT id: RULE_OR_GROUP
            let hit_id = if full_id {
                suggestion.source().to_string()
            } else {
                suggestion
                    .source()
                    .split('/')
                    .nth(1)
                    .unwrap_or(suggestion.source())
                    .to_string()
            };
            // beside the hits, not inside them: their four fields are what
            // the parity scripts and the HTTP front-end read
            messages.push(suggestion.message().to_string());
            hits.push((
                hit_id,
                suggestion.span().byte().start,
                suggestion.span().byte().end,
                suggestion.replacements().to_vec(),
            ));
        }
        serde_json::ser::to_writer(
            &mut out,
            &serde_json::json!({ "i": i, "text": text, "hits": hits, "messages": messages }),
        )
        .unwrap();
        writeln!(out).unwrap();
        // flush per line: long-lived consumers (the HTTP front-end keeps the
        // process open) must not wait for the 8 KB BufWriter to fill up
        out.flush().unwrap();
    }
}
