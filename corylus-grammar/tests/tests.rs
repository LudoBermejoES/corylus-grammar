use std::convert::TryInto;

use lazy_static::lazy_static;
use corylus_grammar::{rule::id::Category, types::Position, Rules, Tokenizer};
use quickcheck_macros::quickcheck;

const TOKENIZER_PATH: &str = "../storage/en_tokenizer.bin";
const RULES_PATH: &str = "../storage/en_rules.bin";

lazy_static! {
    static ref TOKENIZER: Tokenizer = Tokenizer::new(TOKENIZER_PATH).unwrap();
    static ref RULES: Rules = Rules::new(RULES_PATH).unwrap();
}

#[test]
fn can_tokenize_empty_text() {
    let sentences: Vec<_> = TOKENIZER.pipe("").collect();
    assert!(sentences.is_empty());
}

#[test]
fn handles_whitespace_correctly() {
    // preceding whitespace has to be included, trailing whitespace behavior is unspecified
    let text = "  hello.\ttest.\t\t";

    let mut sentences = TOKENIZER.pipe(text);
    assert_eq!(
        &text[sentences.next().unwrap().span().byte().clone()],
        "  hello.\t"
    );
    assert_eq!(
        &text[sentences.next().unwrap().span().byte().clone()],
        "test.\t"
    );
    assert_eq!(sentences.next(), None);
}

#[quickcheck]
fn can_tokenize_anything(text: String) -> bool {
    let _: Vec<_> = TOKENIZER.pipe(&text).collect();
    true
}

#[test]
fn suggest_indices_are_relative_to_input_text() {
    let suggestions = RULES.suggest(
        "I can due his homework for 10€. I can due his homework.",
        &*TOKENIZER,
    );

    assert_eq!(*suggestions[0].span().char(), 6..9);
    assert_eq!(*suggestions[0].span().byte(), 6..9);

    // LT parity: the CURRENCY rule fires on "10€" (char span 27..30, the €
    // being 3 bytes long in UTF-8).
    assert_eq!(*suggestions[1].span().char(), 27..30);
    assert_eq!(*suggestions[1].span().byte(), 27..32);

    assert_eq!(*suggestions[2].span().char(), 38..41);
    assert_eq!(
        *suggestions[2].span().byte(),
        38 + '€'.len_utf8() - 1..41 + '€'.len_utf8() - 1
    );
}

#[test]
fn sentence_spans_correct() {
    let text = "A short test. A test with emoji 😊.";

    let sentences: Vec<_> = TOKENIZER.pipe(text).collect();
    assert_eq!(sentences.len(), 2);

    assert_eq!(*sentences[0].span().char(), 0..14);
    assert_eq!(*sentences[0].span().byte(), 0..14);

    assert_eq!(*sentences[1].span().char(), 14..34);
    assert_eq!(*sentences[1].span().byte(), 14..37);
}

#[test]
fn token_spans_correct() {
    let text = "A short test. A test with emoji 😊.";

    let tokens: Vec<_> = TOKENIZER
        .pipe(text)
        .map(|x| x.into_iter())
        .flatten()
        .collect();
    assert_eq!(*tokens[0].span().byte(), 0..1);
    assert_eq!(*tokens[0].span().char(), 0..1);

    assert_eq!(*tokens[2].span().char(), 8..12);
    assert_eq!(*tokens[2].span().byte(), 8..12);

    assert_eq!(*tokens[tokens.len() - 2].span().char(), 32..33);
    assert_eq!(*tokens[tokens.len() - 2].span().byte(), 32..36);

    assert_eq!(*tokens[tokens.len() - 1].span().char(), 33..34);
    assert_eq!(*tokens[tokens.len() - 1].span().byte(), 36..37);
}

#[quickcheck]
fn no_gaps_between_sentences(text: String) {
    let mut prev_pos = Position::default();
    let mut contains_sentence = false;

    for sentence in TOKENIZER.pipe(&text) {
        assert_eq!(sentence.span().start(), prev_pos);
        prev_pos += sentence.span().len();

        contains_sentence = true;
    }

    assert_eq!(contains_sentence, !text.trim().is_empty());
}

#[test]
fn rules_can_be_disabled_enabled() {
    let mut rules = Rules::new(RULES_PATH).unwrap();

    let is_flagged = |rules: &Rules| {
        rules
            .suggest("I can due his homework", &*TOKENIZER)
            .iter()
            .any(|x| x.source().to_lowercase().contains("confusion_due_do"))
    };

    // enabled by default
    assert!(is_flagged(&rules));

    rules
        .select_mut(
            &Category::new("confused_words")
                .join("confusion_due_do")
                .into(),
        )
        .for_each(|x| x.disable());

    // disabled now
    assert!(!is_flagged(&rules));

    // disabled by default
    assert!(rules.suggest("I can not go", &*TOKENIZER).is_empty());

    rules
        .select_mut(&"typos/can_not".try_into().unwrap())
        .for_each(|x| x.enable());

    // enabled now
    assert!(!rules.suggest("I can not go", &*TOKENIZER).is_empty());
}

#[test]
fn suggest_only_reaches_default_off_overlapped_and_builtin_rules() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let ids = |text: &str, id: &str| -> Vec<String> {
        rules
            .suggest_only(text, &*TOKENIZER, id)
            .iter()
            .map(|s| s.source().to_string())
            .collect()
    };

    // off by default
    assert!(rules.suggest("I can not go", &*TOKENIZER).is_empty());
    assert_eq!(ids("I can not go", "TYPOS/CAN_NOT/0"), ["TYPOS/CAN_NOT/0"]);

    // built-ins: the speller wins the overlap, which hides the casing rule
    let all = rules.suggest("teh cat sat.", &*TOKENIZER);
    assert!(all.iter().all(|s| s.source() != "UPPERCASE_SENTENCE_START"));
    for id in ["MORFOLOGIK_RULE_EN_US", "UPPERCASE_SENTENCE_START"] {
        assert_eq!(ids("teh cat sat.", id), [id]);
    }
}

#[test]
fn builtins_work_after_the_first_sentence() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();

    // token offsets count from the start of the text, not of the sentence
    let found = rules.suggest("It was fine. Hello there , friend.", &*TOKENIZER);
    assert!(found
        .iter()
        .any(|s| s.source() == "COMMA_PARENTHESIS_WHITESPACE" && s.replacements()[0] == ","));

    // used to panic: a byte offset inside the apostrophe
    rules.suggest(
        "It was to be expected … but he reckoned that the faucet’s nut needed only one more turn.",
        &*TOKENIZER,
    );
}

#[test]
fn english_curly_apostrophe_reads_like_the_straight_one() {
    let mut tokenizer = Tokenizer::new(TOKENIZER_PATH).unwrap();
    tokenizer.set_english_apostrophes(true);
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = |text: &str| -> Vec<_> {
        rules
            .suggest(text, &tokenizer)
            .iter()
            .map(|s| (s.source().to_string(), s.span().char().clone()))
            .collect()
    };

    for text in [
        "It works, but it doesn’t scale.",
        "We’re going, aren’t we.",
        "I can’t hardly wait.",
        "I said ‘hello’ to the dogs’ owner.",
    ] {
        assert_eq!(found(text), found(&text.replace('’', "'").replace('‘', "'")), "{}", text);
    }
}

#[test]
fn english_contractions_are_split_like_languagetool() {
    let mut tokenizer = Tokenizer::new(TOKENIZER_PATH).unwrap();
    tokenizer.set_english_apostrophes(true);
    let words = |text: &str| -> Vec<String> {
        tokenizer
            .pipe(text)
            .flat_map(|s| {
                s.iter()
                    .map(|t| t.word().as_str().to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    };

    assert_eq!(words("doesn't"), ["does", "n't"]);
    assert_eq!(words("Can’t"), ["Ca", "n't"]);
    assert_eq!(words("It's"), ["It", "'s"]);
    assert_eq!(words("o'clock"), ["o'clock"]);

    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    for text in ["He don't like it.", "He don’t like it."] {
        let found = rules.suggest(text, &tokenizer);
        assert!(found.iter().any(|s| s.source().contains("/HE_VERB_AGR/")), "{}", text);
    }
    assert!(rules.suggest("I can't go and we won't stay.", &tokenizer).is_empty());
}

#[test]
fn repetition_rules_do_not_fire_on_the_first_occurrence() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = rules.suggest("Thank you for your help.", &*TOKENIZER);
    assert!(
        found.iter().all(|s| !s.source().contains("REP_THANK_YOU_FOR")),
        "{:?}",
        found
    );
}

#[test]
fn ellipsis_before_lowercase_does_not_end_the_sentence() {
    for text in &["... from its Old English meaning.", "He said... there will be none."] {
        assert_eq!(TOKENIZER.pipe(text).count(), 1, "{}", text);
    }
}

#[test]
fn overlapping_subrules_keep_the_first_like_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    for (text, expected) in &[
        ("Your so good.", "YOUR_YOU_RE/0"),
        ("The whole story is just a tis...", "A_NNS/0"),
    ] {
        let found: Vec<_> = rules
            .suggest(text, &*TOKENIZER)
            .iter()
            .map(|s| s.source().to_string())
            .collect();
        assert!(found.iter().any(|id| id.ends_with(expected)), "{}: {:?}", text, found);
    }
}

#[test]
fn suggestion_templates_survive_the_filter() {
    let (tokenizer, rules) = ("../storage/es_tokenizer.bin", "../storage/es_rules.bin");
    if !std::path::Path::new(rules).exists() {
        eprintln!("SKIPPED: no Spanish binaries in storage/");
        return;
    }
    let tokenizer = Tokenizer::new(tokenizer).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let found = rules.suggest("Ha leido todo el libro.", &tokenizer);
    assert!(
        found
            .iter()
            .any(|s| s.replacements().iter().any(|r| r == "Ha leído")),
        "{:?}",
        found
    );
}

#[test]
fn date_filters_read_token_positions_like_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = rules.suggest(
        "IGD Convention - Monday, 7th October 2014",
        &*TOKENIZER,
    );
    assert!(
        found
            .iter()
            .any(|s| s.replacements().to_vec() == vec!["Tuesday, 7th", "Monday, 6th"]),
        "{:?}",
        found
    );
}

#[test]
fn compound_words_get_a_hyphen_suggestion() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/en_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/en_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "en").unwrap();
    let found = |text| {
        rules
            .suggest(text, &tokenizer)
            .into_iter()
            .filter(|s| s.source().starts_with("EN_COMPOUNDS"))
            .map(|s| s.replacements().to_vec())
            .collect::<Vec<_>>()
    };
    assert_eq!(found("I now have a part time job."), vec![vec!["part-time"]]);
    assert!(found("I now have a part-time job.").is_empty());
}

#[test]
fn spanish_question_mark_looks_for_the_opening_mark() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let found = |text| {
        rules
            .suggest(text, &tokenizer)
            .into_iter()
            .filter(|s| s.source() == "ES_QUESTION_MARK")
            .map(|s| s.replacements()[0].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(found("Qué pasa?"), vec!["¿Qué"]);
    assert_eq!(found("Oye, qué pasa?"), vec!["¿qué"]);
    assert!(found("Hola, ¿cómo estáis?").is_empty());
}

#[test]
fn proper_nouns_get_their_capitals() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/en_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/en_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "en").unwrap();
    let found = |text| {
        rules
            .suggest(text, &tokenizer)
            .into_iter()
            .filter(|s| s.source() == "EN_SPECIFIC_CASE")
            .map(|s| s.replacements()[0].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(found("I really like Harry potter."), vec!["Harry Potter"]);
    assert!(found("I really like Harry Potter.").is_empty());
}

#[test]
fn article_agrees_with_the_sound_of_the_next_word() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = |text: &str| {
        rules
            .suggest(text, &*TOKENIZER)
            .into_iter()
            .filter(|s| s.source() == "EN_A_VS_AN")
            .map(|s| s.replacements()[0].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(found("The train arrived a hour ago."), ["an"]);
    assert_eq!(found("A apple fell."), ["An"]);
    assert!(found("This led to ummah as an exclusive reference.").is_empty());
}

#[test]
fn unpaired_brackets_follow_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let count = |text: &str| {
        rules
            .suggest(text, &*TOKENIZER)
            .iter()
            .filter(|s| s.source() == "EN_UNPAIRED_BRACKETS")
            .count()
    };
    assert_eq!(count("He lived in a (large house."), 1);
    assert_eq!(count("The increase may be well over 1.5mg (27 mu mol )."), 0);
    assert_eq!(count("a) this is it."), 0);
    assert_eq!(count("First a) this is it."), 1);
}

#[test]
fn spelling_follows_the_dictionary_case_and_splits_words() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    for (lang, text, word, suggestion) in [
        ("en", "He is learning english now.", "english", Some("English")),
        ("en", "That is alot of work.", "alot", Some("a lot")),
        ("en", "I realise that now.", "realise", Some("realize")),
        ("en", "See uscourts.gov for it.", "uscourts", None),
        ("es", "La casa es casi toda residencal.", "residencal", Some("residen cal")),
        ("es", "Usa la fuente Times New Roman.", "New", None),
    ] {
        let rules = format!("{}/{}_rules.bin", dir, lang);
        if !std::path::Path::new(&rules).exists() {
            eprintln!("SKIPPED: no {}", rules);
            continue;
        }
        let tokenizer = Tokenizer::new(format!("{}/{}_tokenizer.bin", dir, lang)).unwrap();
        let rules = Rules::with_lang(rules, lang).unwrap();
        let found = rules
            .suggest(text, &tokenizer)
            .into_iter()
            .find(|s| {
                let span = s.span().char();
                s.source().starts_with("MORFOLOGIK")
                    && text.chars().skip(span.start).take(span.end - span.start).eq(word.chars())
            })
            .map(|s| s.replacements().to_vec());
        match suggestion {
            Some(s) => assert!(found.clone().unwrap_or_default().contains(&s.to_string()), "{}: {:?}", text, found),
            None => assert!(found.is_none(), "{}: {:?}", text, found),
        }
    }
}

#[test]
fn negated_tokens_and_contractions_match_like_languagetool() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/en_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/en_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "en").unwrap();
    let fires = |text, id: &str| {
        rules
            .suggest(text, &tokenizer)
            .iter()
            .any(|s| s.source().contains(id))
    };
    assert!(fires("I thin you are right.", "I_THIN"));
    assert!(!fires("How do I thin out?", "I_THIN"));
    assert!(fires("We'are happy.", "WE_APOSTROPHE_ARE"));
}

#[test]
fn english_speller_suggests_like_languagetool() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/en_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/en_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "en").unwrap();
    let speller = |text: &str| -> Vec<(String, Vec<String>)> {
        rules
            .suggest_only(text, &tokenizer, "MORFOLOGIK_RULE_EN_US")
            .iter()
            .map(|s| {
                let span = s.span().char();
                let flagged = text.chars().skip(span.start).take(span.end - span.start);
                (flagged.collect(), s.replacements().to_vec())
            })
            .collect()
    };
    // a misplaced space is one match over both words
    for (text, flagged, first) in [
        ("We are g oing home.", "g oing", "going"),
        ("I want to thanky ou today.", "thanky ou", "thank you"),
    ] {
        let found = speller(text);
        assert_eq!(found.len(), 1, "{:?}", found);
        assert_eq!((found[0].0.as_str(), found[0].1[0].as_str()), (flagged, first));
    }
    assert_eq!(speller("They lended me a book.")[0].1[0], "lent");
    // no splits that leave a suffix
    assert_eq!(speller("It occured to me.")[0].1, ["occurred"]);
}

#[test]
fn spanish_speller_flags_letters_and_splits_like_languagetool() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let speller = |text| rules.suggest_only(text, &tokenizer, "MORFOLOGIK_RULE_ES");
    assert_eq!(speller("La z y la b son letras.").len(), 2);
    // a match without replacements must not break correct()
    rules.correct("La z y la b son letras.", &tokenizer);
    assert_eq!(speller("Vino a casa2.")[0].replacements()[0], "casa 2");
}

#[test]
fn spanish_date_check_works_without_the_optional_comma() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    for text in ["Lunes, 7 de octubre de 2014.", "Lunes 7 de octubre de 2014."] {
        let found = rules.suggest_only(text, &tokenizer, "SEMANTICS/ES_DATE_WEEKDAY/0");
        assert_eq!(found.len(), 1, "{}", text);
    }
}

#[test]
fn messages_read_like_languagetool() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let message = |text: &str, id: &str| {
        rules
            .suggest(text, &tokenizer)
            .into_iter()
            .find(|s| s.source().contains(id))
            .map(|s| s.message().to_string())
    };
    assert_eq!(
        message("hola a todos.", "UPPERCASE").as_deref(),
        Some("Esta frase no empieza con mayúscula.")
    );
    assert_eq!(
        message("Haber si vienes.", "HABER_AVER").as_deref(),
        Some("¿Quería decir «a ver si»?")
    );
}

#[test]
fn match_with_lemma_takes_the_form_of_the_token() {
    let found = RULES.suggest("He sent him an email.", &TOKENIZER);
    assert!(
        found
            .iter()
            .any(|s| s.replacements().iter().any(|r| r == "emailed him")),
        "{:?}",
        found
    );
}

#[test]
fn english_words_in_spanish_are_not_spelling_mistakes() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let found = rules.suggest("Leí \"The History of the Danes\" ayer.", &tokenizer);
    assert!(found.is_empty(), "{:?}", found);
}

#[test]
fn speller_accepts_listed_phrases_dashes_and_dropped_g() {
    // without a language the speller does not run
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = rules.suggest(
        "Neil Gaiman says the status quo of the Israeli–Palestinian conflict keeps givin' trouble.",
        &TOKENIZER,
    );
    assert!(
        found.iter().all(|s| !s.source().contains("MORFOLOGIK")),
        "{:?}",
        found
    );
}

#[test]
fn speller_checks_after_ellipsis_and_inside_compounds_like_languagetool() {
    let flagged = |rules: &Rules, tokenizer: &Tokenizer, text: &str| -> Vec<String> {
        rules
            .suggest(text, tokenizer)
            .iter()
            .filter(|s| s.source().contains("MORFOLOGIK"))
            .map(|s| {
                text.chars()
                    .skip(s.span().start().char)
                    .take(s.span().end().char - s.span().start().char)
                    .collect()
            })
            .collect()
    };
    let en = Rules::with_lang(RULES_PATH, "en").unwrap();
    assert_eq!(
        flagged(
            &en,
            &TOKENIZER,
            "He said ...ith a well-known and well-xzyzing voice about Wernicke–Korsakof syndrome."
        ),
        ["ith", "well-xzyzing", "Korsakof"]
    );

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    assert_eq!(
        flagged(&rules, &tokenizer, "No lo savía—dijo ...ayerr."),
        ["lo savía", "ayerr"]
    );
}

#[test]
fn text_rules_and_segmentation_read_like_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let flagged = |text: &str| -> Vec<String> {
        rules
            .suggest(text, &TOKENIZER)
            .iter()
            .filter(|s| {
                ["WORD_REPEAT_RULE", "DOUBLE_PUNCTUATION", "UNPAIRED", "UPPERCASE_SENTENCE", "MORFOLOGIK"]
                    .iter()
                    .any(|family| s.source().contains(family))
            })
            .map(|s| {
                text.chars()
                    .skip(s.span().start().char)
                    .take(s.span().end().char - s.span().start().char)
                    .collect()
            })
            .collect()
    };
    assert_eq!(flagged("This is is the the end.."), ["is is", "the the", ".."]);
    let fine = "He had had it, so so much that that was it. Ha ha!";
    assert!(flagged(fine).is_empty(), "{:?}", flagged(fine));
    let fine = "They were sayin' it at 2 p.m. in Germany (www.example.net).";
    assert!(flagged(fine).is_empty(), "{:?}", flagged(fine));
}

#[test]
fn quotes_and_brackets_pair_across_sentences() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let unpaired = |text: &str| -> Vec<usize> {
        rules
            .suggest(text, &TOKENIZER)
            .iter()
            .filter(|s| s.source().contains("UNPAIRED"))
            .map(|s| s.span().start().char)
            .collect()
    };
    let fine = "\"Upstairs. She has been waiting (since noon. Maybe longer).\"";
    assert!(unpaired(fine).is_empty(), "{:?}", unpaired(fine));
    assert_eq!(unpaired("He left. She said \"wait. Then nothing."), [18]);
}

#[test]
fn whitespace_rules_see_the_text_like_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = |id: &str, text: &str| -> Vec<(usize, usize, String)> {
        rules
            .suggest_only(text, &TOKENIZER, id)
            .iter()
            .map(|s| (s.span().start().char, s.span().end().char, s.replacements()[0].clone()))
            .collect()
    };
    let hit = |from, to, replacement: &str| vec![(from, to, replacement.to_string())];
    assert_eq!(found("WHITESPACE_RULE", "He came  yesterday."), hit(7, 9, " "));
    let comma = "COMMA_PARENTHESIS_WHITESPACE";
    assert_eq!(found(comma, "Hey,you there."), hit(3, 7, ", you"));
    assert_eq!(found(comma, "Hey , you."), hit(3, 5, ","));
    assert!(found(comma, "It costs .5 or 1,000 at example .com, see ./run.").is_empty());
    // each double space is a match, also one character apart
    let spaces = rules.suggest("This  is  a  test.", &TOKENIZER);
    let starts: Vec<_> = spaces.iter().map(|s| s.span().start().char).collect();
    assert_eq!(starts, [4, 8, 11]);
    let glued = "SENTENCE_WHITESPACE";
    assert_eq!(found(glued, "The end.Next one."), hit(8, 12, " Next"));
    assert!(found(glued, "The end.  Next one.\nLast one.").is_empty());
}

#[test]
fn dialogue_dashes_separate_words() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let rules = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&rules).exists() {
        eprintln!("SKIPPED: no {}", rules);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    // the first word of the line is seen by the rules, and the dialogue has no false alarm
    let found = rules.suggest("—Haber si vienes.", &tokenizer);
    assert!(
        found.iter().any(|s| s.replacements().iter().any(|r| r == "A ver")),
        "{:?}",
        found
    );
    assert!(rules.suggest("—Lo digo porque es verdad.", &tokenizer).is_empty());
}

#[test]
fn grammar_rule_beats_a_vs_an_on_the_same_word() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = rules.suggest("I saw the sign an ran away.", &*TOKENIZER);
    let ids: Vec<_> = found.iter().map(|s| s.source()).collect();
    assert_eq!(ids.len(), 1, "{:?}", ids);
    assert!(ids[0].contains("PAST_AN_PAST"), "{:?}", ids);
}

#[test]
fn filter_numbers_skip_the_sentence_start() {
    let (tokenizer, rules) = ("../storage/es_tokenizer.bin", "../storage/es_rules.bin");
    if !std::path::Path::new(rules).exists() {
        eprintln!("SKIPPED: no Spanish binaries in storage/");
        return;
    }
    let tokenizer = Tokenizer::new(tokenizer).unwrap();
    let rules = Rules::with_lang(rules, "es").unwrap();
    let found = rules.suggest("Los medico pudieron devolverle la salud.", &tokenizer);
    assert!(
        found.iter().any(|s| s.span().char().clone() == (4..10)
            && s.replacements().iter().any(|r| r == "médico")),
        "{:?}",
        found
    );
}

#[test]
fn a_following_sentence_keeps_the_sentence_end_tag() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let found = rules.suggest(
        "Her name was Rosalie and she was my best friend. Yes.",
        &*TOKENIZER,
    );
    assert!(found.is_empty(), "{:?}", found);
}

#[test]
fn noun_phrase_number_comes_from_its_head_like_languagetool() {
    let chunk = |text: &str| {
        let sentence = TOKENIZER.pipe(text).next().unwrap();
        let chunks = sentence.iter().next().unwrap().chunks().to_vec();
        chunks
    };
    assert_eq!(chunk("The British Isles."), ["B-NP-plural"]);
    assert_eq!(chunk("The British Isles and North-Western Europe."), ["B-NP-singular"]);
}

#[test]
fn tokens_are_tagged_like_languagetool() {
    let tags = |tokenizer: &Tokenizer, text: &str, word: &str| {
        let sentence = tokenizer.pipe(text).next().unwrap();
        let token = sentence.iter().find(|t| t.word().as_str() == word).unwrap();
        let mut tags: Vec<_> =
            token.word().tags().iter().map(|t| t.pos().as_str().to_string()).collect();
        tags.retain(|t| !t.is_empty());
        tags.sort();
        tags.dedup();
        tags
    };
    // a phrase replaces the tags of its words, also when capitalized
    assert_eq!(tags(&TOKENIZER, "After all we left.", "After"), ["RB"]);
    // an exception for the sentence end that also asks for a text
    assert_eq!(tags(&TOKENIZER, "Happy thanksgiving!", "Happy"), ["JJ"]);
    // an optional element keeps the words it took: "lost" is also a noun
    assert_eq!(tags(&TOKENIZER, "She has just lost the game.", "lost"), ["JJ", "NN", "VBD", "VBN"]);
    // a rule that skips words has no limit
    let long = format!("You can open your books{} now.", " and books".repeat(20));
    assert_eq!(tags(&TOKENIZER, &long, "open"), ["VB"]);
    // rules for every language
    assert_eq!(tags(&TOKENIZER, "See uscourts.gov today.", "gov"), ["NN", "_IS_URL"]);

    if !std::path::Path::new("../storage/es_tokenizer.bin").exists() {
        eprintln!("SKIPPED: no Spanish binaries in storage/");
        return;
    }
    let es = Tokenizer::new("../storage/es_tokenizer.bin").unwrap();
    assert_eq!(tags(&es, "Sin embargo, llueve.", "embargo"), ["LOC_ADV"]);
    // removing readings by lemma alone
    assert_eq!(tags(&es, "Si podemos evitarlo.", "podemos"), ["VMIP1P0"]);
    // a filter leaves a word without the wanted tag as it is
    assert_eq!(tags(&es, "No genero nada nuevo.", "nada"), ["RG", "RG_before"]);
    // `replace` with only a tag
    assert_eq!(tags(&es, "No hay mas.", "mas"), ["RG", "RG_before"]);
    // words that are not in the dictionary, tagged by their parts
    assert_eq!(
        tags(&es, "Lo dijo perogrullescamente.", "perogrullescamente"),
        ["RG", "RG_before"]
    );
    assert_eq!(tags(&es, "Son nacional-populistas.", "nacional-populistas"), ["AQ0CP0"]);
}

#[test]
fn rules_mark_the_same_place_in_a_second_sentence() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let currency = |text: &str| -> Vec<(usize, usize)> {
        rules
            .suggest(text, &TOKENIZER)
            .iter()
            .filter(|s| s.source().contains("CURRENCY"))
            .map(|s| (s.span().start().char, s.span().end().char))
            .collect()
    };
    assert_eq!(currency("I have 5$ for you."), [(7, 9)]);
    assert_eq!(currency("The café is closed. I have 5$ for you."), [(27, 29)]);

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let path = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&path).exists() {
        eprintln!("SKIPPED: no {}", path);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let rules = Rules::with_lang(path, "es").unwrap();
    // the filter counts the sentence start as the first element of the pattern
    let mut found = rules.suggest("Mañana será así. África es bonito.", &tokenizer);
    found.retain(|s| s.source().contains("CONCORDANCIAS_ATRIBUTO"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].span().char(), &(27..33));
    assert_eq!(found[0].replacements(), ["bonita"]);
}

#[test]
fn addresses_are_one_token_like_languagetool() {
    let words = |text: &str| -> Vec<String> {
        TOKENIZER
            .pipe(text)
            .flat_map(|s| s.iter().map(|t| t.word().as_str().to_string()).collect::<Vec<_>>())
            .collect()
    };
    assert_eq!(words("See https://a.org/b_(c)?d=1, ok"), ["See", "https://a.org/b_(c", ")", "?", "d", "=", "1", ",", "ok"]);
    assert_eq!(words("At www.a-b.com."), ["At", "www.a-b.com", "."]);
}

/// (rule, flagged text, first replacement) of every match.
fn found(rules: &Rules, tokenizer: &Tokenizer, text: &str) -> Vec<(String, String, String)> {
    rules
        .suggest(text, tokenizer)
        .iter()
        .map(|s| {
            let id = s.source().split('/').nth(1).unwrap_or_else(|| s.source());
            (
                id.to_string(),
                text[s.span().byte().clone()].to_string(),
                s.replacements().first().cloned().unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn rules_over_the_whole_text_follow_languagetool() {
    let rules = Rules::with_lang(RULES_PATH, "en").unwrap();
    let mut tokenizer = Tokenizer::new(TOKENIZER_PATH).unwrap();
    tokenizer.set_english_apostrophes(true);
    for (text, id, flagged, replacement) in [
        (
            "Moreover, he ran home. Moreover, he ate a lot.",
            "ENGLISH_WORD_REPEAT_BEGINNING_RULE",
            "Moreover",
            "Besides",
        ),
        (
            "He likes archaeology. She likes archeology, too.",
            "EN_WORD_COHERENCY",
            "archeology",
            "archaeology",
        ),
        ("We ate crisps.", "EN_US_SIMPLE_REPLACE_CRISPS", "crisps", "chips"),
        (
            "I have proscribed you a course of antibiotics.",
            "ENGLISH_WRONG_WORD_IN_CONTEXT_PROSCRIBED_PRESCRIBED",
            "proscribed",
            "prescribed",
        ),
        (
            "In the Baha'i view, souls live on.",
            "EN_DIACRITICS_REPLACE_ORTHOGRAPHY_BAHA_Q_I",
            "Baha'i",
            "Bahá'í",
        ),
        ("Glace fruit is nice.", "EN_DIACRITICS_REPLACE_ORTHOGRAPHY_GLACE", "Glace", "Glacé"),
        ("We met Abu Zubaidah there.", "EN_MULTITOKEN_SPELLING_TWO", "Abu Zubaidah", "Abu Zubaydah"),
        ("So, the whistle blower left.", "EN_COMPOUNDS_WHISTLE_BLOWER", "whistle blower", "whistle-blower"),
        // the style rule on the same place loses to the speller
        ("I ordered a Cdrom with it.", "MORFOLOGIK_RULE_EN_US", "Cdrom", "CDROM"),
        // reported without a replacement
        ("Five different Duan's are celebrated.", "SPURIOUS_APOSTROPHE", "Duan's", ""),
    ] {
        let expected = (id.to_string(), flagged.to_string(), replacement.to_string());
        assert_eq!(found(&rules, &tokenizer, text), [expected], "{}", text);
    }
    // a blank line ends the sentence, with or without a full stop
    for (text, id, flagged) in [
        ("He ran home.\n\nshe ate a lot.", "UPPERCASE_SENTENCE_START", "she"),
        ("Moreover, he ran.\n\nMoreover, he ate.", "ENGLISH_WORD_REPEAT_BEGINNING_RULE", "Moreover"),
    ] {
        let all = found(&rules, &tokenizer, text);
        assert!(all.iter().any(|m| m.0 == id && m.1 == flagged), "{}: {:?}", text, all);
    }
    for text in ["Ma'am, I got it.", "I read draw.io today. draw.io is good."] {
        assert_eq!(found(&rules, &tokenizer, text), [], "{}", text);
    }
}

#[test]
fn repeated_words_count_along_the_text_in_picky_mode() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");
    let path = format!("{}/es_rules.bin", dir);
    if !std::path::Path::new(&path).exists() {
        eprintln!("SKIPPED: no {}", path);
        return;
    }
    let tokenizer = Tokenizer::new(format!("{}/es_tokenizer.bin", dir)).unwrap();
    let mut rules = Rules::with_lang(path, "es").unwrap();
    assert_eq!(found(&rules, &tokenizer, "Lo vi el 4 ago 2013 en casa."), []);
    let text = "Es importante ir. Es importante volver. Es importante comer.";
    let repeated = |rules: &Rules| {
        let all = found(rules, &tokenizer, text);
        all.iter().filter(|m| m.0 == "REP_IMPORTANTE").count()
    };
    assert_eq!(repeated(&rules), 0);
    rules.set_picky_enabled(true);
    assert_eq!(repeated(&rules), 2);
}

#[test]
fn a_binary_read_from_a_stream_gives_the_results_of_its_file() {
    let open = |path| std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let tokenizer = Tokenizer::from_reader(open(TOKENIZER_PATH)).unwrap();
    let mut streamed = Rules::from_reader(open(RULES_PATH)).unwrap();
    let options = RULES_PATH.replace("rules.bin", "speller_meta.txt");
    // without a language the speller does not run
    streamed.set_lang("en", &std::fs::read_to_string(options).unwrap_or_default());
    let mut mapped = Rules::with_lang(RULES_PATH, "en").unwrap();
    let mut spelling = false;
    // checking does not need the examples
    mapped.discard_examples();
    assert!(mapped.rules().iter().all(|rule| rule.examples().is_empty()));

    for text in [
        "She was not been here since Monday.",
        "I can due his homework for 10€. We went to New York City.",
        "He dont like teh color of of the the car.",
    ] {
        let tokens = |tokenizer: &Tokenizer| format!("{:?}", tokenizer.pipe(text).collect::<Vec<_>>());
        assert_eq!(tokens(&tokenizer), tokens(&TOKENIZER));
        let found = streamed.suggest(text, &tokenizer);
        assert_eq!(found, mapped.suggest(text, &TOKENIZER));
        spelling |= found.iter().any(|s| s.source().contains("MORFOLOGIK"));
    }
    assert!(spelling, "no spelling error found");
}

#[test]
fn an_open_parenthesis_in_a_long_paragraph_does_not_stop_the_check() {
    for (lang, sentence, wrong) in &[
        ("es", "El perro come pan y luego se va a dormir. ", "Ha leido todo el libro. "),
        ("en", "The dog eats bread and then goes to sleep. ", "I can due his homework. "),
    ] {
        let rules = format!("../storage/{}_rules.bin", lang);
        if !std::path::Path::new(&rules).exists() {
            eprintln!("SKIPPED: no {}", rules);
            continue;
        }
        let tokenizer = Tokenizer::with_lang(format!("../storage/{}_tokenizer.bin", lang), lang).unwrap();
        let rules = Rules::with_lang(rules, lang).unwrap();
        let text = format!("({}{}{}", sentence.repeat(200), wrong, sentence.repeat(200));
        assert_eq!(tokenizer.pipe(&text).count(), 401, "{}", lang);
        let at = 1 + sentence.len() * 200;
        let found = rules.suggest(&text, &tokenizer);
        assert!(found.iter().any(|s| (at..at + wrong.len()).contains(&s.span().byte().start)), "{}", lang);
    }
}
