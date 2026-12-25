//! LT's Java rules that need more than one sentence, or a table of words in context, for
//! Spanish and English: `WordRepeatBeginningRule`, `WordCoherencyRule`, `RepeatedPatternRule`,
//! `WrongWordInContextRule`, `AmericanReplaceRule` and `EnglishDiacriticsRule`.

use crate::builtins::uppercase_first_char;
use crate::rule::filter_data::SpellerDict;
use crate::rule::filter_java::preserve_case;
use crate::rules::{Variant, Variants};
use crate::types::{Sentence, Suggestion, Token};
use crate::types::Span;
use crate::utils::{clock::Clock, regex::Regex};
use crate::utils::{is_title_case, is_uppercase};
use once_cell::sync::Lazy;
use std::collections::{HashMap, HashSet};

/// Ids of these rules. The ones that end in `_` go on with the word they flag.
pub(crate) fn ids(lang: Option<&str>) -> &'static [&'static str] {
    match lang {
        Some("en") => &[
            "ENGLISH_WORD_REPEAT_BEGINNING_RULE",
            "EN_WORD_COHERENCY",
            "ENGLISH_WRONG_WORD_IN_CONTEXT",
            "EN_US_SIMPLE_REPLACE",
            "EN_DIACRITICS_REPLACE_ORTHOGRAPHY",
        ],
        Some("es") => &[
            "SPANISH_WRONG_WORD_IN_CONTEXT",
            "CORYLUS_DIALOGUE/DIALOGO_ESPACIO_ANTES_DE_RAYA/0",
            "CORYLUS_DIALOGUE/DIALOGO_INCISO_SIN_VERBO_DE_HABLA/0",
            "CORYLUS_DIALOGUE/DIALOGO_PUNTO_ANTES_DE_INCISO/0",
            "CORYLUS_DIALOGUE/DIALOGO_PUNTUACION_TRAS_INCISO/0",
            "CORYLUS_DIALOGUE/DIALOGO_RAYA_DE_CIERRE/0",
        ],
        _ => &[],
    }
}

/// The matches of all the sentences of a text.
pub(crate) fn matches(
    text: &str,
    sentences: &[Sentence],
    lang: Option<&str>,
    variants: Variants,
    speller: Option<&SpellerDict>,
    clock: &Clock,
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let mut run = |rule: &dyn Fn() -> Vec<Suggestion>| {
        if !clock.over() {
            out.extend(rule());
        }
    };
    match lang {
        Some("en") => {
            run(&|| repeated_beginnings(sentences));
            run(&|| mixed_variants(sentences));
            for sentence in sentences {
                run(&|| wrong_words_in_context(sentence, &EN_CONTEXT));
                if variants.american() {
                    run(&|| replaced_phrases(sentence, &BRITISH));
                }
                if let Variants::One(variant) = variants {
                    run(&|| other_variant(sentence, variant, speller));
                }
                run(&|| replaced_phrases(sentence, &DIACRITICS));
            }
        }
        Some("es") => {
            run(&|| crate::dialogue::mistakes(text, sentences));
            for sentence in sentences {
                run(&|| wrong_words_in_context(sentence, &ES_CONTEXT));
            }
        }
        _ => {}
    }
    out
}

/// Whether a rule (`CATEGORY/GROUP/N`) takes for an error what is right in British English.
/// They come from the en-US files of LanguageTool; the other rules of those files
/// ("on a whole another", "spell checker.”.") hold in both variants.
pub(crate) fn is_american(id: &str) -> bool {
    let mut parts = id.split('/');
    let category = parts.next().unwrap_or("");
    matches!(category, "BRITISH_ENGLISH" | "AMERICAN_ENGLISH_STYLE")
        || matches!(
            parts.next().unwrap_or(""),
            "ANY_MORE"
                | "DATE_FUTURE_VERB_PAST_US"
                | "FOR_EVER_US"
                | "HAPPY_CHRISTMAS"
                | "HOME_COMPOUNDS_EN_US"
                | "MISSING_PERIOD_AFTER_ABBREVIATION"
                | "PER_CENT"
                | "QUOTATION_MARKS_COMMA"
                | "STREET_LIGHTS_COMPOUND"
                | "US_ONE_ENTITY"
        )
}

// ---------------------------------------------------------------------------
// EN_US_VARIANT, EN_GB_VARIANT
// ---------------------------------------------------------------------------

/// Spelling of the other variant, in lowercase -> spelling of this one.
struct VariantWords {
    british: HashMap<String, &'static str>,
    american: HashMap<String, &'static str>,
}

static VARIANT_WORDS: Lazy<VariantWords> = Lazy::new(|| {
    let only_american: HashSet<_> =
        data_lines(include_str!("builtin_data/en/en-US-only.txt")).collect();
    let mut words = VariantWords { british: HashMap::new(), american: HashMap::new() };
    for line in data_lines(include_str!("builtin_data/en/en-US-GB.txt")) {
        if let Some((american, british)) = line.trim().split_once(';') {
            words.british.insert(british.to_lowercase(), american);
            if only_american.contains(american) {
                words.american.insert(american.to_lowercase(), british);
            }
        }
    }
    words
});

/// The words written as in the other variant. LanguageTool finds them with its speller.
fn other_variant(
    sentence: &Sentence,
    variant: Variant,
    speller: Option<&SpellerDict>,
) -> Vec<Suggestion> {
    let (id, words, other) = match variant {
        Variant::American => ("EN_US_VARIANT", &VARIANT_WORDS.british, "British"),
        Variant::British => ("EN_GB_VARIANT", &VARIANT_WORDS.american, "American"),
    };
    let mut out = Vec::new();
    for token in sentence.iter() {
        let word = token.word().as_str();
        let right = match words.get(&word.to_lowercase()) {
            Some(right) => *right,
            None => continue,
        };
        // the dictionary is American: "vice" is right in both variants
        if variant == Variant::American && speller.map_or(false, |s| s.is_correct(word)) {
            continue;
        }
        out.push(Suggestion::new(
            id.to_string(),
            format!("‘{}’ is {} English.", word, other),
            token.span().clone(),
            vec![preserve_case(right, word)],
        ));
    }
    out
}

/// The part of LT's specific ids that comes from the text: `StringTools.toId`.
pub(crate) fn to_id(text: &str) -> String {
    let is_letter = |c: char| matches!(c, 'A'..='Z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{de}');
    let id = text.to_uppercase().replace('\'', "_Q_");
    id.chars().map(|c| if is_letter(c) { c } else { '_' }).collect()
}

// ---------------------------------------------------------------------------
// repeated patterns
// ---------------------------------------------------------------------------

/// Counts the matches of a rule group with `min_prev_matches` along the text.
#[derive(Default)]
pub(crate) struct Repetitions {
    /// tokens from the start of the text to each match so far
    positions: Vec<usize>,
}

impl Repetitions {
    /// Whether a match at `token` has enough earlier ones close by.
    pub(crate) fn add(&mut self, token: usize, (previous, distance): (usize, usize)) -> bool {
        self.positions.push(token);
        let earlier = self.positions.len().checked_sub(1 + previous);
        earlier.map_or(false, |i| token - self.positions[i] < distance)
    }
}

// ---------------------------------------------------------------------------
// ENGLISH_WORD_REPEAT_BEGINNING_RULE
// ---------------------------------------------------------------------------

/// Adverbs LT offers for one another, and the expressions it adds to them.
const ADVERBS: &[(&[&str], &[&str])] = &[
    (
        &["Besides", "Moreover", "Also", "Additionally", "Furthermore"],
        &["In addition", "As well as"],
    ),
    (
        &["Nonetheless", "Alternatively", "Nevertheless"],
        &["Even so", "On the other hand"],
    ),
    (
        &["Absolutely", "Clearly", "Obviously", "Definitely", "Indeed", "Importantly", "Undoubtedly"],
        &[],
    ),
    (&["Especially", "Specifically", "Particularly"], &[]),
];

fn repeated_beginnings(sentences: &[Sentence]) -> Vec<Suggestion> {
    const NOT_WORDS: &[&str] = &[":", "–", "-", "✔️", "➡️", "—", "⭐️", "⚠️"];
    let is_exception = |w: &str| NOT_WORDS.contains(&w) || ["The", "A", "An"].contains(&w);
    let mut out = Vec::new();
    let (mut last, mut before_last) = (String::new(), String::new());
    let mut ended = false;
    for sentence in sentences {
        let tokens: Vec<&Token> = sentence.iter().take(3).collect();
        let word = tokens.first().map_or("", |t| t.word().as_str());
        let is_word = word.chars().count() > 1 || word.chars().all(char::is_alphabetic);
        if tokens.len() == 3
            && is_word
            && ended
            && word == last
            && !tokens.iter().any(|t| is_exception(t.word().as_str()))
        {
            let group = ADVERBS.iter().find(|(adverbs, _)| adverbs.contains(&word));
            let start = match group {
                Some(_) => Some("Two successive sentences begin with the same adverb."),
                None if before_last == word => {
                    Some("Three successive sentences begin with the same word.")
                }
                None => None,
            };
            if let Some(start) = start {
                let is_pronoun =
                    tokens[0].word().tags().iter().any(|data| data.pos().as_str() == "PRP");
                let replacements: Vec<String> = if is_pronoun {
                    let word = if word == "I" { word.to_string() } else { word.to_lowercase() };
                    ["Furthermore, ", "Likewise, ", "Not only that, but "]
                        .iter()
                        .map(|s| format!("{}{}", s, word))
                        .collect()
                } else {
                    group.map_or(Vec::new(), |(adverbs, more)| {
                        let others = adverbs.iter().filter(|a| **a != word);
                        others.chain(more.iter()).map(|a| a.to_string()).collect()
                    })
                };
                out.push(Suggestion::new(
                    "ENGLISH_WORD_REPEAT_BEGINNING_RULE".to_string(),
                    format!("{} Consider rewording the sentence or use a thesaurus to find a synonym.", start),
                    tokens[0].span().clone(),
                    replacements,
                ));
            }
        }
        let text = sentence.text().trim();
        ended = text.ends_with(|c| ".?!".contains(c)) && text.chars().count() > 1 && !text.contains('\n');
        before_last = std::mem::replace(&mut last, word.to_string());
    }
    out
}

// ---------------------------------------------------------------------------
// EN_WORD_COHERENCY
// ---------------------------------------------------------------------------

static VARIANTS: Lazy<HashMap<&'static str, Vec<&'static str>>> = Lazy::new(|| {
    let mut out: HashMap<_, Vec<_>> = HashMap::new();
    for line in data_lines(include_str!("builtin_data/en/coherency.txt")) {
        if let Some((a, b)) = line.split_once(';') {
            out.entry(a).or_default().push(b);
            out.entry(b).or_default().push(a);
        }
    }
    out
});

fn mixed_variants(sentences: &[Sentence]) -> Vec<Suggestion> {
    let mut out = Vec::new();
    // variant that should not appear -> the one the text used first
    let mut used: HashMap<&str, &str> = HashMap::new();
    for token in sentences.iter().flat_map(|s| s.iter()) {
        let text = token.word().as_str();
        let mut lemmas: Vec<&str> = Vec::new();
        for data in token.word().tags() {
            let lemma = if data.lemma().as_str().is_empty() { text } else { data.lemma().as_str() };
            if !lemmas.contains(&lemma) {
                lemmas.push(lemma);
            }
        }
        if lemmas.is_empty() {
            lemmas.push(text);
        }
        for lemma in lemmas {
            if let Some(first) = used.get(lemma) {
                let replacement = replace_first(text, lemma, first);
                if replacement.to_lowercase() != text.to_lowercase() {
                    let upper = text.starts_with(char::is_uppercase);
                    out.push(Suggestion::new(
                        "EN_WORD_COHERENCY".to_string(),
                        format!(
                            "Do not mix variants of the same word (‘{}’ and ‘{}’) within a single text.",
                            lemma, first
                        ),
                        token.span().clone(),
                        vec![if upper { uppercase_first_char(&replacement) } else { replacement }],
                    ));
                }
                break;
            } else if let Some((lemma, others)) = VARIANTS.get_key_value(lemma) {
                used.extend(others.iter().map(|other| (*other, *lemma)));
            }
        }
    }
    out
}

/// Java's `replaceFirst("(?i)" + from, to)`.
fn replace_first(text: &str, from: &str, to: &str) -> String {
    let regex = Regex::new(format!("(?i){}", from));
    let found = regex.find_iter(text).next().map(|m| (m.start(), m.end()));
    match found {
        Some((start, end)) => [&text[..start], to, &text[end..]].concat(),
        None => text.to_string(),
    }
}

fn data_lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
}

// ---------------------------------------------------------------------------
// ENGLISH_WRONG_WORD_IN_CONTEXT, SPANISH_WRONG_WORD_IN_CONTEXT
// ---------------------------------------------------------------------------

struct ContextTable {
    id: &'static str,
    /// the context is looked for in the lemmas, not in the words
    lemmas: bool,
    rows: Vec<ContextRow>,
}

/// Two words that are confused; `[0]` and `[1]` of each field belong to each one.
struct ContextRow {
    words: [Regex; 2],
    contexts: [Regex; 2],
    parts: [&'static str; 2],
    explanations: [&'static str; 2],
}

static EN_CONTEXT: Lazy<ContextTable> = Lazy::new(|| ContextTable {
    id: "ENGLISH_WRONG_WORD_IN_CONTEXT",
    lemmas: false,
    rows: context_rows(include_str!("builtin_data/en/wrong_word_in_context.txt")),
});

static ES_CONTEXT: Lazy<ContextTable> = Lazy::new(|| ContextTable {
    id: "SPANISH_WRONG_WORD_IN_CONTEXT",
    lemmas: true,
    rows: context_rows(include_str!("builtin_data/es/wrong_word_in_context.txt")),
});

fn context_rows(text: &'static str) -> Vec<ContextRow> {
    let whole = |s: &str| {
        let (flag, s) = s.strip_prefix("(?i)").map_or(("", s), |s| ("(?i)", s));
        Regex::new(format!(r"{}\b({})\b", flag, s))
    };
    data_lines(text)
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .filter(|c| c.len() >= 6)
        .map(|c| ContextRow {
            words: [whole(c[0]), whole(c[1])],
            contexts: [whole(c[4]), whole(c[5])],
            parts: [c[2], c[3]],
            explanations: [c.get(6).copied().unwrap_or(""), c.get(7).copied().unwrap_or("")],
        })
        .collect()
}

fn wrong_words_in_context(sentence: &Sentence, table: &ContextTable) -> Vec<Suggestion> {
    let tokens: Vec<&Token> = sentence.iter().collect();
    let mut out = Vec::new();
    for row in &table.rows {
        let find = |i: usize| tokens.iter().find(|t| row.words[i].is_match(t.word().as_str()));
        let (token, wrong) = match (find(0), find(1)) {
            (Some(token), None) => (token, 0),
            (None, Some(token)) => (token, 1),
            _ => continue,
        };
        let right = 1 - wrong;
        let has_context = |i: usize| {
            tokens.iter().any(|t| {
                if table.lemmas {
                    t.word().tags().iter().any(|d| row.contexts[i].is_match(d.lemma().as_str()))
                } else {
                    row.contexts[i].is_match(t.word().as_str())
                }
            })
        };
        if !has_context(right) || has_context(wrong) {
            continue;
        }
        let word = token.word().as_str();
        let replacement =
            preserve_case(&replace_first(word, row.parts[wrong], row.parts[right]), word);
        let (meant, written) = (row.explanations[right], row.explanations[wrong]);
        let explained = !meant.is_empty() && !written.is_empty();
        let message = match (table.id.starts_with("SPANISH"), explained) {
            (true, true) => {
                format!("¿Quería decir «{}» ({}) en vez de «{}» ({})?", replacement, meant, word, written)
            }
            (true, false) => format!("¿Quería decir «{}» en vez de «{}»?", replacement, word),
            (false, true) => format!(
                "Possibly confused word: Did you mean “{}” (= {}) instead of ‘{}’ (= {})?",
                replacement, meant, word, written
            ),
            (false, false) => format!(
                "Possibly confused word: Did you mean “{}” instead of ‘{}’?",
                replacement, word
            ),
        };
        out.push(Suggestion::new(
            format!("{}_{}_{}", table.id, to_id(word), to_id(&replacement)),
            message,
            token.span().clone(),
            vec![replacement],
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// EN_US_SIMPLE_REPLACE, EN_DIACRITICS_REPLACE_ORTHOGRAPHY
// ---------------------------------------------------------------------------

/// Wrong phrases of LT's `AbstractSimpleReplaceRule2`, in lowercase, with their replacements.
struct PhraseTable {
    id: &'static str,
    phrases: HashMap<String, &'static str>,
    /// bytes of the longest phrase
    longest: usize,
    /// what the message says of the phrase
    message: &'static str,
}

static BRITISH: Lazy<PhraseTable> = Lazy::new(|| {
    phrase_table(
        "EN_US_SIMPLE_REPLACE",
        include_str!("builtin_data/en/replace_us.txt"),
        "is a common British expression. Consider using expressions more common to American English.",
    )
});

static DIACRITICS: Lazy<PhraseTable> = Lazy::new(|| {
    phrase_table(
        "EN_DIACRITICS_REPLACE_ORTHOGRAPHY",
        include_str!("builtin_data/en/diacritics.txt"),
        "is an imported foreign name or expression, which originally has a diacritic.",
    )
});

fn phrase_table(id: &'static str, data: &'static str, message: &'static str) -> PhraseTable {
    let phrases: HashMap<_, _> = data_lines(data)
        .filter_map(|line| line.split('#').next()?.trim().split_once('='))
        .flat_map(|(wrong, right)| wrong.split('|').map(move |w| (w.to_lowercase(), right)))
        .collect();
    let longest = phrases.keys().map(String::len).max().unwrap_or(0);
    PhraseTable { id, phrases, longest, message }
}

fn replaced_phrases(sentence: &Sentence, table: &PhraseTable) -> Vec<Suggestion> {
    let tokens: Vec<&Token> = sentence.iter().collect();
    let is_word = |t: &&Token| {
        let word = t.word().as_str();
        word.chars().any(char::is_alphabetic) && !word.contains(|c: char| c.is_ascii_digit())
    };
    let sentence_start = tokens.iter().position(is_word).unwrap_or(0);
    let mut out: Vec<Suggestion> = Vec::new();
    let mut from = sentence_start;
    while from < tokens.len() {
        let mut phrase = String::new();
        let mut found = None;
        for (i, token) in tokens.iter().enumerate().skip(from) {
            if i > from && token.has_space_before() {
                phrase.push(' ');
            }
            phrase.push_str(token.word().as_str());
            if phrase.len() > table.longest {
                break;
            }
            if let Some(right) = table.phrases.get(&phrase.to_lowercase()) {
                found = Some((i, phrase.clone(), *right));
            }
        }
        let (last, phrase, right) = match found {
            Some(found) => found,
            None => {
                from += 1;
                continue;
            }
        };
        let first_word = phrase.split(' ').next().unwrap_or("");
        let replacements: Vec<String> = right
            .split('|')
            .map(|r| {
                if is_uppercase(&phrase) {
                    r.to_uppercase()
                } else if from == sentence_start || is_title_case(first_word) {
                    uppercase_first_char(r)
                } else {
                    r.to_string()
                }
            })
            .collect();
        if !replacements.contains(&phrase) {
            out.push(Suggestion::new(
                format!("{}_{}", table.id, to_id(&phrase)),
                format!("‘{}’ {}", phrase, table.message),
                Span::from_positions(tokens[from].span().start(), tokens[last].span().end()),
                replacements,
            ));
        }
        from = last + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repetition_needs_earlier_matches_close_by() {
        let run = |at: &[usize], limits| {
            let mut seen = Repetitions::default();
            at.iter().map(|&token| seen.add(token, limits)).collect::<Vec<_>>()
        };
        assert_eq!(run(&[1, 9, 20], (2, 120)), [false, false, true]);
        assert_eq!(run(&[1, 30, 40], (1, 20)), [false, false, true]);
        assert_eq!(run(&[1, 100, 121, 130], (2, 120)), [false, false, false, true]);
    }

    #[test]
    fn the_tables_load() {
        assert_eq!(VARIANTS["archeology"], ["archaeology"]);
        assert_eq!(BRITISH.phrases["crisps"], "chips");
        assert_eq!(DIACRITICS.phrases["baha'i"], "Bahá'í");
        assert_eq!(to_id("Baha'i"), "BAHA_Q_I");
        assert_eq!(EN_CONTEXT.rows.len(), 12 - 1);
        assert_eq!(ES_CONTEXT.rows.len(), 3);
        assert_eq!(replace_first("infligió", "li", "rin"), "infringió");
    }
}
