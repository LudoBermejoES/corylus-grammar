//! Ports of LanguageTool's Java-only built-in rules that have no XML
//! representation.

use crate::types::{Sentence, Span, Suggestion};
use crate::utils::regex::Regex;
use once_cell::sync::Lazy;

/// Cross-sentence context of the text-level built-ins, mirroring the state
/// `UppercaseSentenceStartRule` carries while iterating over the sentences of
/// a text (`lastParagraphString`, `isPrevSentenceNumberedList`).
pub(crate) struct TextRuleContext {
    /// This sentence is the only sentence of the checked text
    /// (LT skips single-word one-sentence texts).
    pub is_only_sentence: bool,
    /// The last significant token of the previous sentence, if any.
    pub prev_last_token: Option<String>,
    /// The previous sentence looked like a numbered list item ("1. foo").
    pub prev_numbered_list: bool,
    /// The previous sentence, with the spaces after it.
    pub previous_text: String,
    /// The line of this sentence, read up to its start.
    pub line: crate::dialogue::Line,
    /// The text opens with a hyphen and a space, and no comment of the narrator shows that it is
    /// dialogue, as in "- Hola - dijo Ana".
    pub is_list_item: bool,
    /// For rules that ask whether a suggestion is a word the tagger knows.
    pub tagger: Option<std::sync::Arc<crate::tokenizer::tag::Tagger>>,
    /// This sentence's share of the matches found over the whole text; `None` when the
    /// sentence is checked on its own.
    pub unpaired: Option<Vec<Suggestion>>,
    /// This sentence's share of the matches of the rules that read the whole text.
    pub text_level: Vec<Suggestion>,
}

impl Default for TextRuleContext {
    fn default() -> Self {
        TextRuleContext {
            is_only_sentence: false,
            prev_last_token: None,
            prev_numbered_list: false,
            previous_text: String::new(),
            line: Default::default(),
            is_list_item: false,
            tagger: None,
            unpaired: None,
            text_level: Vec::new(),
        }
    }
}

// Java's Pattern.matches() is a full match; the anchors keep onig equivalent.
static NUMERALS_EN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\A(?:[a-z]|m{0,4}(?:c[md]|d?c{0,3})(?:x[cl]|l?x{0,3})(?:i[xv]|v?i{0,3}))\z".to_string())
});
static ONLY_LOWERCASE_START: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\A[a-z][A-Z].*\z".to_string()));
static CAMEL_CASE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\A[a-z]+[A-Z][A-Za-z]+\z".to_string()));
static NO_PROTOCOL_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\A(?:[a-zA-Z0-9][a-zA-Z0-9-]+\.)?[a-zA-Z0-9][a-zA-Z0-9-]+\.[a-zA-Z0-9][a-zA-Z0-9-]+/.*\z".to_string(),
    )
});
static E_MAIL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?<!:)\A@?\b[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@((\[[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\])|(([a-zA-Z\-0-9]+\.)+[a-zA-Z]{2,}))\b\z"#.to_string(),
    )
});
static DIGIT_DOT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\A\d+\. .*\z".to_string()));
static LINEBREAK_DIGIT_DOT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\A.*\n\d+\. \z".to_string()));

static EXCEPTIONS: Lazy<[&'static str; 7]> =
    Lazy::new(|| ["n", "w", "x86", "ⓒ", "ø", "cc", "pH"]);

/// Whether the text starts with "1. " (numbered list detection for the next sentence).
pub(crate) fn is_numbered_list_item(sentence_text: &str) -> bool {
    DIGIT_DOT.is_match(sentence_text) || LINEBREAK_DIGIT_DOT.is_match(sentence_text)
}

/// The last significant (non trailing whitespace/quote) token of a sentence,
/// as `UppercaseSentenceStartRule` tracks between sentences.
pub(crate) fn last_significant_token(sentence: &Sentence) -> Option<String> {
    let tokens: Vec<_> = sentence.iter().collect();
    if tokens.is_empty() {
        return None;
    }
    let last = tokens[tokens.len() - 1].word().as_str().to_string();
    if is_whitespace_or_quote(&last) && tokens.len() >= 2 {
        Some(tokens[tokens.len() - 2].word().as_str().to_string())
    } else {
        Some(last)
    }
}

fn is_whitespace_or_quote(token: &str) -> bool {
    // Java WHITESPACE_OR_QUOTE is a single-char class used with matches()
    let mut chars = token.chars();
    match chars.next() {
        Some(c) => chars.next().is_none() && is_ws_or_quote_char(c),
        None => false,
    }
}

fn is_ws_or_quote_char(c: char) -> bool {
    matches!(
        c,
        ' ' | '"' | '\'' | '„' | '«' | '»' | '‘' | '’' | '“' | '”' | '\n'
    )
}

fn is_quote_start(token: &str) -> bool {
    let base = [
        "\"", "'", "„", "»", "«", "“", "‘", "¡", "¿",
    ];
    base.contains(&token)
}

fn is_url(token: &str) -> bool {
    for protocol in ["http", "https", "ftp"] {
        if token.starts_with(&format!("{protocol}://")) {
            return true;
        }
    }
    token.starts_with("www.") || NO_PROTOCOL_URL.is_match(token)
}

fn is_email(token: &str) -> bool {
    E_MAIL.is_match(token)
}

fn contains_digit(token: &str) -> bool {
    token.chars().any(|c| c.is_ascii_digit())
}

/// Port of `StringTools.uppercaseFirstChar` (the one-argument version; LT's
/// rule does not use the Dutch IJ variant).
pub(crate) fn uppercase_first_char(s: &str) -> String {
    if s.is_empty() {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() == 1 {
        // Java: str.toUpperCase(Locale.ENGLISH) - a full string uppercasing
        return chars[0].to_uppercase().collect();
    }
    let len = chars.len() - 1;
    let mut pos = 0;
    while len > pos && !chars[pos].is_alphanumeric() {
        pos += 1;
    }
    let first = chars[pos];
    // Java's Character.toUpperCase is a single-character mapping: characters
    // whose uppercase form is multi-char (e.g. ß -> SS) are returned unchanged
    let upper = {
        let mut it = first.to_uppercase();
        let len = it.len();
        match (len, it.next()) {
            (1, Some(c)) => c,
            _ => first,
        }
    };
    let mut out: String = chars[..pos].iter().collect();
    out.push(upper);
    out.extend(chars[pos + 1..].iter());
    out
}

fn is_immunized(token: &crate::types::Token) -> bool {
    token.chunks().iter().any(|c| c == "_immunized")
}

/// Whether LT's one-word replace rules skip a token: tagged, or not for the speller.
pub(crate) fn is_tagged_or_ignored(token: &crate::types::Token) -> bool {
    is_spelling_ignored_token(token)
        || token.word().tags().iter().any(|t| {
            let pos = t.pos().as_str();
            !matches!(pos, "" | "UNKNOWN" | "SENT_END" | "PARA_END") && !pos.starts_with("_PUNCT")
        })
}

fn is_spelling_ignored_token(token: &crate::types::Token) -> bool {
    token
        .chunks()
        .iter()
        .any(|c| c == "_ignore_spelling" || c == "_immunized")
        // set by the disambiguation rules for English words inside other languages
        || token
            .word()
            .tags()
            .iter()
            .any(|tag| tag.pos().as_str() == "_english_ignore_")
}

/// Port of `UppercaseSentenceStartRule.match` for a single sentence with the
/// text-level state of the previous sentence.
pub(crate) fn uppercase_sentence_start(
    sentence: &Sentence,
    ctx: &TextRuleContext,
    lang: Option<&str>,
) -> Vec<Suggestion> {
    let tokens: Vec<_> = sentence.iter().collect();
    // LT bails out if there is no real token next to SENT_START
    if tokens.is_empty() {
        return Vec::new();
    }
    // Not useful to complain about a single-word single-sentence text
    if ctx.is_only_sentence && tokens.len() == 1 {
        return Vec::new();
    }

    let first = tokens[0].word().as_str();

    // real-token index LT checks (its matchTokenPos minus the SENT_START token)
    let mut idx = 0usize;
    // ignore leading quote characters (tokens.length >= 3 there => 2 real tokens)
    if tokens.len() >= 2 && is_quote_start(first) {
        idx = 1;
    }
    // LanguageTool skips the line of dialogue that opens with a dash: "—¿vienes?"
    let opens_dialogue = lang == Some("es")
        && ctx.line.at_start
        && !ctx.is_list_item
        && first.chars().all(|c| crate::dialogue::DASHES.contains(&c))
        && tokens.get(1).map_or(false, |t| t.span().start() == tokens[0].span().end());
    if opens_dialogue {
        idx = if tokens.len() >= 3 && is_quote_start(tokens[1].word().as_str()) { 2 } else { 1 };
    }

    let check_token = tokens[idx].word().as_str();

    // the last significant token of this sentence (trailing whitespace or
    // quote ignored)
    let mut last_token = tokens[tokens.len() - 1].word().as_str().to_string();
    if is_whitespace_or_quote(&last_token) && tokens.len() >= 2 {
        last_token = tokens[tokens.len() - 2].word().as_str().to_string();
    }

    let mut prevent_error = false;
    if ctx.prev_last_token.as_deref() == Some(",") || ctx.prev_last_token.as_deref() == Some(";") {
        prevent_error = true;
    }
    if contains_digit(check_token) {
        prevent_error = true;
    }
    // Java's SENTENCE_END1 = "[.?!…]|": matches only the empty string or a
    // single end punctuation. If the previous sentence ended with a real
    // word, this sentence must end with ./?/!/… for the error to count.
    let prev_is_empty_or_punct = match ctx.prev_last_token.as_deref() {
        None => true,
        Some("") => true,
        Some(t) => t.chars().count() == 1 && matches!(t, "." | "?" | "!" | "…"),
    };
    if !prev_is_empty_or_punct && !matches!(last_token.as_str(), "." | "?" | "!" | "…") {
        prevent_error = true;
    }
    // allow lowercase enumerations like "a)" and "iv.", and the number of a section, "—iv—"
    if idx + 1 < tokens.len() {
        let next = tokens[idx + 1].word().as_str();
        if NUMERALS_EN.is_match(check_token) && (next == "." || next == ")" || (opens_dialogue && next == "—")) {
            prevent_error = true;
        }
    }
    if ctx.prev_numbered_list
        || is_url(check_token)
        || is_email(check_token)
        || is_immunized(tokens[0])
        || tokens[idx].word().tags().iter().any(|t| t.pos().as_str() == "_IS_URL")
    {
        prevent_error = true;
    }

    if !check_token.is_empty() {
        let first_char = check_token.chars().next().unwrap();
        let capitalized = uppercase_first_char(check_token);
        if capitalized != check_token
            && !prevent_error
            && first_char.is_lowercase()
            && !ONLY_LOWERCASE_START.is_match(check_token)
            && !EXCEPTIONS.contains(&check_token)
            && !CAMEL_CASE.is_match(check_token)
        {
            let span = Span::from_positions(tokens[idx].span().start(), tokens[idx].span().end());
            return vec![Suggestion::new(
                "UPPERCASE_SENTENCE_START".to_string(),
                "This sentence does not start with an uppercase letter.".to_string(),
                span,
                vec![capitalized],
            )];
        }
    }

    Vec::new()
}

/// The entries of an embedded word list.
fn wordlist(text: &'static str) -> Vec<&'static str> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .collect()
}

macro_rules! static_ref {
    ($ty:ty = $expr:expr) => {{
        static LIST: Lazy<$ty> = Lazy::new(|| $expr);
        &*LIST
    }};
}

/// Rule id the WORD_REPEAT family emits for a language (LT renames it
/// per language). Keep in sync with `builtin_suggestions`.
pub(crate) fn repeat_rule_id(lang: Option<&str>) -> &'static str {
    match lang {
        Some("es") => "SPANISH_WORD_REPEAT_RULE",
        Some("en") => "ENGLISH_WORD_REPEAT_RULE",
        _ => "WORD_REPEAT_RULE",
    }
}

/// LT `WordRepeatRule` and its Spanish and English subclasses: adjacent
/// identical words.
pub(crate) fn word_repeat(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    let lang = match lang {
        Some(l) => l,
        None => return Vec::new(),
    };
    let tokens: Vec<_> = sentence.iter().collect();
    if tokens.len() < 2 {
        return Vec::new();
    }
    word_repeat_es_en(&tokens, lang)
}

fn word_repeat_es_en(tokens: &[&crate::types::Token], lang: &str) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let mut prev = String::new();
    for (i, token) in tokens.iter().enumerate() {
        let word = token.word().as_str();
        if is_immunized(token) {
            prev.clear();
            continue;
        }
        let mut chars = word.chars();
        let single_non_letter =
            chars.next().map_or(true, |c| !c.is_alphabetic()) && chars.next().is_none();
        let is_word = !single_non_letter && !word.chars().all(|c| c.is_numeric() || c == ' ');
        if i > 0
            && is_word
            && prev == word.to_lowercase()
            && !repeat_is_fine(tokens, i, lang)
        {
            let first = tokens[i - 1];
            let start = first.span().start();
            let end = token.span().end();
            out.push(Suggestion::new(
                repeat_rule_id(Some(lang)).to_string(),
                "Possible typo: you repeated a word.".to_string(),
                Span::new(start.byte..end.byte, start.char..end.char),
                vec![first.word().as_str().to_string()],
            ));
        }
        prev = word.to_lowercase();
    }
    out
}

/// The `ignore` of LT's `SpanishWordRepeatRule`, `EnglishWordRepeatRule` and their base class.
/// `i` is the second of the two equal words.
fn repeat_is_fine(tokens: &[&crate::types::Token], i: usize, lang: &str) -> bool {
    let word = |k: usize| tokens.get(k).map_or("", |t| t.word().as_str());
    let same = |k: usize, w: &str| word(k).to_lowercase() == w.to_lowercase();
    let pos = |k: usize, tags: &[&str]| {
        tokens.get(k).map_or(false, |t| {
            t.word()
                .tags()
                .iter()
                .any(|d| tags.iter().any(|tag| d.pos().as_str().contains(tag)))
        })
    };
    let (before, this) = (word(i - 1), word(i));
    // names like "Duran Duran"
    let names = [
        "Phi", "Li", "Xiao", "Duran", "Wagga", "Abdullah", "Nwe", "Pago", "Cao",
    ];
    let name = before == this && names.contains(&this);

    if lang == "es" {
        return name || pos(i, &["_allow_repeat"]) || pos(i - 1, &["_allow_repeat"]);
    }

    let twice = |w: &str| same(i - 1, w) && same(i, w);
    let next = |w: &str| i + 1 < tokens.len() && same(i + 1, w);
    let back = |n: usize| if i >= n { word(i - n) } else { "" };
    let single_letter = |w: &str| w.len() == 1 && w.chars().all(|c| c.is_ascii_alphabetic());
    let logged = |w: &str| {
        matches!(
            w,
            "log" | "logs" | "logged" | "sign" | "signs" | "signed"
        )
    };
    const ALWAYS: &[&str] = &[
        "aye", "blah", "mau", "uh", "paw", "cha", "yum", "wop", "woop", "fnarr", "fnar", "ha",
        "omg", "boo", "tick", "twinkle", "ta", "la", "x", "hi", "ho", "heh", "jay", "walla", "sri",
        "hey", "hah", "oh", "ouh", "chop", "ring", "beep", "bleep", "yeah", "gout", "quack",
        "meow", "squawk", "whoa", "si", "honk", "brum", "chi", "santorio", "lapu", "chow", "shh",
        "yummy", "boom", "bye", "ah", "aah", "bang", "woof", "wink", "yes", "tsk", "hush", "ding",
        "choo", "miu", "tuk", "yadda", "doo", "sapiens", "tse", "no", "bora",
    ];
    // the three-word cases of the Java rule
    let tripled = next(this) || (i >= 2 && same(i - 2, this));
    let spelled_out = single_letter(this) && i >= 2 && single_letter(back(2)) && single_letter(word(i + 1));

    if ((twice("did") || twice("do") || twice("does")) && next("n't"))
        || (twice("her")
            && i >= 2
            && pos(i - 2, &["VB", "VBP", "VBZ", "VBG", "VBD", "VBN"])
            && pos(i + 1, &["NN", "NNS", "NN:U", "NN:UN", "NNP"]))
        || (twice("had") && i >= 2 && pos(i - 2, &["PRP", "NN"]))
        || (twice("that") && pos(i + 1, &["MD", "NN", "PRP$", "JJ", "VBZ", "VBD"]))
        || (twice("can") && pos(i - 1, &["NN"]))
        || (twice("hip") && next("hooray"))
        || (twice("bam") && next("bigelow"))
        || (twice("wild") && next("west"))
        || (twice("far") && next("away"))
        || (twice("so") && (next("much") || next("many")))
        || (twice("s") && i >= 2 && matches!(back(2), "'" | "\u{2019}" | "`" | "\u{b4}" | "\u{2018}"))
        || (twice("in") && (logged(back(3)) || logged(back(2))))
        || ((twice("a") || twice("on")) && back(2) == ".")
        || tripled
        || spelled_out
        || ALWAYS.iter().any(|w| twice(w))
        || (twice("wait") && i == 1)
    {
        return true;
    }
    if this.ends_with("ay") {
        if (before == "may" && this == "May")
            || (before == "May" && this == "may")
            || (word(0) == "May" && word(1) == "May")
        {
            return true;
        }
    } else if this.ends_with("ill") {
        return (before == "will" && this == "Will")
            || (before == "Will" && this == "will")
            || (word(0) == "Will" && word(1) == "Will");
    }
    name
}

/// Inventory of the rule ids the built-in (Java-only in LT) families can
/// emit for this language. Mirrors the arms of `Rules::builtin_suggestions`;
/// keep in sync when porting new builtin families.
pub(crate) fn builtin_ids(
    lang: Option<&str>,
    filter_data: &crate::rule::filter_data::FilterData,
) -> Vec<String> {
    let mut out = Vec::new();
    out.push("UPPERCASE_SENTENCE_START".to_string());
    out.push(repeat_rule_id(lang).to_string());
    // not in text_family_ids: overlaps with XML rules are settled by priority
    if lang == Some("en") {
        out.push("EN_A_VS_AN".to_string());
        out.push("EN_COMPOUNDS".to_string());
        out.push("EN_SPECIFIC_CASE".to_string());
    }
    if lang == Some("es") {
        out.push("ES_COMPOUNDS".to_string());
        out.push("ES_QUESTION_MARK".to_string());
    }
    for id in text_family_ids(lang) {
        out.push(id.to_string());
    }
    if let Some(tables) = filter_data.simple_replace.as_ref() {
        for t in tables {
            out.push(t.prefix.clone());
        }
    }
    out.extend(crate::text_rules::ids(lang).iter().map(|id| id.to_string()));
    out
}

/// Ids of the text-level families (`DOUBLE_PUNCTUATION`, `WHITESPACE_RULE`,
/// `COMMA_PARENTHESIS_WHITESPACE`, `UNPAIRED_BRACKETS`/`EN_UNPAIRED_QUOTES`)
/// that LT 6.5 runs for this language at the default level — must mirror
/// the gate tables of the four ported functions.
pub(crate) fn text_family_ids(lang: Option<&str>) -> Vec<&'static str> {
    let mut out = Vec::new();
    let lang = match lang {
        Some(l) => l,
        None => return out,
    };
    if let Some(cfg) = text_cfg(lang) {
        if !cfg.dbl.is_empty() {
            out.push(cfg.dbl);
        }
        if cfg.ws {
            out.push("WHITESPACE_RULE");
        }
        if lang == "en" {
            out.push("SENTENCE_WHITESPACE");
        }
        for id in [cfg.comma, cfg.comma_close_bracket, cfg.comma_open_bracket] {
            if !id.is_empty() && !out.contains(&id) {
                out.push(id);
            }
        }
        if let Some(u) = cfg.unp {
            if u.brackets && !out.contains(&u.bracket_id) {
                out.push(u.bracket_id);
            }
            if u.quotes && !out.contains(&u.quote_id) {
                out.push(u.quote_id);
            }
        }
    }
    out
}

/// The text LanguageTool shows for a built-in rule, in es and en. `flagged` is the
/// text the match covers. `None` keeps the rule's own message.
pub(crate) fn localized_message(lang: &str, id: &str, flagged: &str) -> Option<String> {
    let es = match lang {
        "es" => true,
        "en" => false,
        _ => return None,
    };
    let pick = |spanish: &str, english: &str| Some(if es { spanish } else { english }.to_string());
    let last = flagged.chars().last()?;
    let other_side = || {
        let pairs = ["()", "[]", "{}", "«»", "“”", "‘’", "¿?", "¡!"];
        pairs
            .iter()
            .find_map(|pair| {
                let mut chars = pair.chars();
                let (open, close) = (chars.next()?, chars.next()?);
                match last {
                    c if c == open => Some(close),
                    c if c == close => Some(open),
                    _ => None,
                }
            })
            .unwrap_or(last)
    };

    match id {
        "UPPERCASE_SENTENCE_START" => pick(
            "Esta frase no empieza con mayúscula.",
            "This sentence does not start with an uppercase letter.",
        ),
        "EN_CONTRACTION_SPELLING" => Some("Possible spelling mistake found.".into()),
        "ES_UNPAIRED_BRACKETS" => Some(format!(
            "Símbolo desparejado: Parece que falta un ‘{}’.",
            other_side()
        )),
        "EN_UNPAIRED_BRACKETS" | "EN_UNPAIRED_QUOTES" => Some(format!(
            "Unpaired symbol: ‘{}’ seems to be missing",
            other_side()
        )),
        "WHITESPACE_RULE" => pick(
            "Posible error tipográfico: múltiples espacios en blanco",
            "Possible typo: you repeated a whitespace",
        ),
        "DOUBLE_PUNCTUATION" if last == ',' => {
            pick("Dos comas consecutivas", "Two consecutive commas")
        }
        "DOUBLE_PUNCTUATION" => pick("Dos puntos consecutivos", "Two consecutive dots"),
        "COMMA_PARENTHESIS_WHITESPACE" => match (flagged.chars().next()?, last) {
            ('(', _) => pick(
                "No se deja un espacio después de un paréntesis izquierdo.",
                "Don’t put a space after the opening parenthesis.",
            ),
            (_, ')') => pick(
                "No se deja un espacio antes de un paréntesis derecho.",
                "Don’t put a space before the closing parenthesis.",
            ),
            (_, '.') => pick(
                "No se deja un espacio antes del punto.",
                "Don’t put a space before the full stop.",
            ),
            _ if flagged.contains(|c| "\"'“”‘’".contains(c)) => pick(
                "No se deja un espacio a ambos lados de unas comillas.",
                "Don’t put a space on both sides of a quote symbol.",
            ),
            (',', _) => pick("Deje un espacio después de coma.", "Put a space after the comma."),
            _ => pick(
                "Se deja un espacio después de coma y nunca antes del signo ortográfico.",
                "Put a space after the comma, but not before the comma.",
            ),
        },
        "EN_A_VS_AN" if flagged.eq_ignore_ascii_case("a") => Some(
            "Use “an” instead of ‘a’ if the following word starts with a vowel sound, e.g. ‘an article’, ‘an hour’.".into(),
        ),
        "EN_A_VS_AN" => Some(
            "Use “a” instead of ‘an’ if the following word doesn’t start with a vowel sound, e.g. ‘a sentence’, ‘a university’.".into(),
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Text-level builtin families ported from LT 6.5 (task-4).
// Language gating follows what the local LT 6.5 server fires at the
// default level (probed 2026-09-28, see delta_log).
// ---------------------------------------------------------------------------

/// LT `DoublePunctuationRule`: two consecutive equal punctuation marks
/// ("..", ",,"). "..." (ellipsis) and numeric contexts are allowed; fr also
/// allows "..," "?.." "!..".
/// LT es `QuestionMarkRule` (`ES_QUESTION_MARK`): a sentence ending in "?" or "!"
/// without "¿" or "¡" is flagged at the word where the question starts.
pub(crate) fn es_question_mark(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    if lang != Some("es") {
        return Vec::new();
    }
    let tokens: Vec<_> = sentence.iter().collect();
    // index 0 is the sentence start, as in LT
    let n = tokens.len() + 1;
    let word = |i: usize| if i == 0 { "" } else { tokens[i - 1].word().as_str() };
    let has_tag = |i: usize, f: &dyn Fn(&str) -> bool| {
        i > 0 && tokens[i - 1].word().tags().iter().any(|d| f(d.pos().as_str()))
    };
    let is_punct = |w: &str| {
        let mut chars = w.chars();
        matches!(chars.next(), Some(c) if !c.is_alphanumeric()) && chars.next().is_none()
    };
    // position of the last closing mark, ignoring those glued to the next word (URLs)
    let closing = |mark: &str| {
        (1..n)
            .rev()
            .find(|&i| {
                word(i) == mark
                    && !(i + 1 < n && !tokens[i].has_space_before() && !is_punct(word(i + 1)))
            })
            .unwrap_or(0)
    };
    let (question, exclamation) = (closing("?"), closing("!"));
    if (question > 1) == (exclamation > 1) {
        return Vec::new(); // neither, or both ("¡¿...?!")
    }

    let mut first = None;
    let mut opened = false;
    for i in 1..n {
        if first.is_none() && !is_punct(word(i)) {
            first = Some(i);
        }
        if (question > 1 && word(i) == "¿" && i < question)
            || (question <= 1 && word(i) == "¡" && i < exclamation)
        {
            opened = true;
        }
        // possibly a sentence end
        if i + 1 < n
            && ((word(i) == "?" && i > question) || (word(i) == "!" && i > exclamation))
        {
            first = None;
        }
        // "..., ¿de qué", "..., ¿para cuál", "..., ¿no?"
        if i > 2 && word(i - 1) == "," {
            let pt_dt = |k: usize| has_tag(k, &|p| p.starts_with("PT") || p.starts_with("DT"));
            let cc = has_tag(i, &|p| p == "CC");
            let sps = has_tag(i, &|p| p == "SPS00");
            let clause = i + 2 < n
                && ((cc && has_tag(i + 1, &|p| p == "SPS00") && pt_dt(i + 2))
                    || (sps && pt_dt(i + 1))
                    || (cc && pt_dt(i + 1))
                    || pt_dt(i)
                    || (cc && matches!(word(i + 1), "no" | "sí")));
            if clause || matches!(word(i), "no" | "sí" | "eh") {
                first = Some(i);
            }
        }
    }
    let i = match first {
        Some(i) if !opened && !has_tag(i, &|p| p == "_english_ignore_") => i,
        _ => return Vec::new(),
    };
    let mark = if question > 1 { "¿" } else { "¡" };
    let span = tokens[i - 1].span();
    vec![Suggestion::new(
        "ES_QUESTION_MARK".to_string(),
        format!("Símbolo desparejado: Parece que falta un '{}'", mark),
        Span::new(
            span.start().byte..span.end().byte,
            span.start().char..span.end().char,
        ),
        vec![format!("{}{}", mark, word(i))],
    )]
}

/// LT `CompoundRuleData`: the sets are keyed by the spelling with spaces instead of hyphens.
struct Compounds {
    /// incorrect spelling -> (suggest hyphenated, suggest joined)
    entries: std::collections::HashMap<String, (bool, bool)>,
    /// entries whose joined form lowercases the later words
    lowercase: Vec<String>,
}

fn parse_compounds(data: &str) -> Compounds {
    let mut c = Compounds { entries: Default::default(), lowercase: Vec::new() };
    for line in data.lines() {
        let line = line.split('#').next().unwrap_or("").trim().replace('-', " ");
        if line.is_empty() {
            continue;
        }
        let (word, hyphen, joined, lower) = match line.chars().last() {
            Some('+') => (&line[..line.len() - 1], false, true, false),
            Some('*') => (&line[..line.len() - 1], true, false, false),
            Some('?') => (&line[..line.len() - 1], false, true, true),
            Some('$') => (&line[..line.len() - 1], true, true, true),
            _ => (&line[..], true, true, false),
        };
        // a word on two lines takes the forms of both
        let forms = c.entries.entry(word.to_string()).or_insert((false, false));
        *forms = (forms.0 || hyphen, forms.1 || joined);
        if lower {
            c.lowercase.push(word.to_string());
        }
    }
    c
}

/// One token of a `CompoundRule` antipattern.
enum Pat {
    /// case-insensitive full match of the word
    W(&'static str),
    /// full match of any POS tag
    P(&'static str),
}

/// LT en `CompoundRule.ANTI_PATTERNS`: tokens matched by one are not checked.
const EN_COMPOUND_ANTIPATTERNS: &[&[Pat]] = {
    use Pat::{P, W};
    &[
        &[W("['’`´‘]"), W("re")],
        &[P("SENT_START|CC|PCT"), W("we|you|they|I|s?he|it"), W("well"), P("VB.*")],
        &[W("how"), W("well"), P("VB.*")],
        &[W("and|&"), W("co")],
        &[W("power"), W("off"), W("key")],
        &[W("see"), W("saw"), W("seen")],
        &[W("forward"), W("looking"), P("IN|TO")],
        &[W("store"), W("front"), W("doors?")],
        &[W("from"), W("surface"), W("to"), W("surface")],
        &[W("senior|junior"), W("year"), W("end")],
        &[W("under"), W("investment"), W("banking")],
        &[W("spring"), W("cleans?|cleaned|cleaning"), W("up|the|my|our|his|her")],
        &[W("series?"), W("a")],
        &[W("hard"), W("time"), P("VBG")],
        &[W("first"), W("ever"), W("green")],
        &[W(".+"), W("\\."), W("(com|io|de|nl|co|net|org|es)")],
    ]
};

fn compound_antipattern_mask(tokens: &[&crate::types::Token]) -> Vec<bool> {
    let patterns = static_ref!(
        Vec<Vec<(bool, Regex)>> = EN_COMPOUND_ANTIPATTERNS
            .iter()
            .map(|p| {
                p.iter()
                    .map(|t| match t {
                        Pat::W(r) => (false, Regex::new(format!("^(?i:{})$", r))),
                        Pat::P(r) => (true, Regex::new(format!("^(?:{})$", r))),
                    })
                    .collect()
            })
            .collect()
    );
    // index 0 is the sentence start
    let mut mask = vec![false; tokens.len() + 1];
    for pattern in patterns.iter() {
        for start in 0..(tokens.len() + 2).saturating_sub(pattern.len()) {
            let matches = pattern.iter().enumerate().all(|(k, (is_pos, regex))| {
                match (start + k).checked_sub(1).map(|i| tokens[i]) {
                    Some(t) if *is_pos => {
                        t.word().tags().iter().any(|d| regex.is_match(d.pos().as_str()))
                    }
                    Some(t) => regex.is_match(t.word().as_str()),
                    None => *is_pos && regex.is_match("SENT_START"),
                }
            });
            if matches {
                mask[start..start + pattern.len()].iter_mut().for_each(|m| *m = true);
            }
        }
    }
    mask.split_off(1)
}

/// LT `AbstractCompoundRule` with the en and es data (`EN_COMPOUNDS`, `ES_COMPOUNDS`).
pub(crate) fn compounds(
    sentence: &Sentence,
    lang: Option<&str>,
    speller: Option<&crate::rule::filter_data::SpellerDict>,
    tagger: Option<&crate::tokenizer::tag::Tagger>,
) -> Vec<Suggestion> {
    let (data, prefix, messages) = match lang {
        Some("en") => (
            static_ref!(Compounds = parse_compounds(include_str!("builtin_data/en/compounds.txt"))),
            "EN_COMPOUNDS",
            [
                "This word is normally spelled with a hyphen.",
                "This word is normally spelled as one.",
                "This expression is normally spelled as one or with a hyphen.",
            ],
        ),
        Some("es") => (
            static_ref!(Compounds = parse_compounds(include_str!("builtin_data/es/compounds.txt"))),
            "ES_COMPOUNDS",
            [
                "Se escribe con un guion.",
                "Se escribe junto sin espacio ni guion.",
                "Se escribe junto o con un guion.",
            ],
        ),
        _ => return Vec::new(),
    };
    let all: Vec<_> = sentence.iter().collect();
    let masked = if lang == Some("en") {
        compound_antipattern_mask(&all)
    } else {
        vec![false; all.len()]
    };
    let tokens: Vec<_> = all
        .iter()
        .enumerate()
        .filter(|(i, t)| !masked[*i] && !is_immunized(t))
        .map(|(_, t)| *t)
        .collect();

    let mut out = Vec::new();
    for start in 0..tokens.len() {
        let mut joined = String::new();
        let mut windows = Vec::new();
        for token in tokens.iter().skip(start).take(5) {
            if token.has_space_before() {
                joined.push(' ');
            }
            joined.push_str(token.word().as_str());
            windows.push((joined.trim().to_string(), token.span().end()));
        }
        for (original, end) in windows.iter().rev() {
            let mut key = original
                .replace(" - ", " ")
                .replace('-', " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            // the first word of a sentence matches with or without its capital
            if start == 0 {
                let mut chars = key.chars();
                if let Some(first) = chars.next() {
                    let lowered: String = first.to_lowercase().chain(chars).collect();
                    if data.entries.contains_key(&lowered) {
                        key = lowered;
                    }
                }
            }
            let (hyphen, merge) = match data.entries.get(&key) {
                Some(e) => *e,
                None => continue,
            };
            if hyphen && !original.contains(' ') {
                break; // already joined
            }
            let hyphenated = original.replace(' ', "-");
            let mut replacements = Vec::new();
            let mut message = messages[0];
            if hyphen {
                replacements.push(hyphenated.clone());
            }
            let all_uppercase_part = original
                .split(' ')
                .any(|p| p != "-" && p == p.to_uppercase());
            if merge && !all_uppercase_part {
                let lower = data.lowercase.iter().any(|w| key.contains(w.as_str()));
                let merged: String = original
                    .replace('-', " ")
                    .split(' ')
                    .enumerate()
                    .map(|(i, part)| {
                        let mut chars = part.chars();
                        match chars.next() {
                            Some(first) if i > 0 && lower => {
                                first.to_lowercase().chain(chars).collect()
                            }
                            _ => part.to_string(),
                        }
                    })
                    .collect();
                replacements.push(merged);
                message = messages[1];
            }
            if key.split(' ').next().map_or(false, |p| p.chars().count() == 1) {
                replacements = vec![hyphenated];
                message = messages[0];
            } else if replacements.len() != 1 {
                message = messages[2];
            }
            for r in replacements.iter_mut() {
                while r.contains("--") {
                    *r = r.replace("--", "-");
                }
            }
            // LT asks the es tagger and the en speller, which also accepts a
            // hyphenated word whose parts are all words
            replacements.retain(|r| {
                r != original
                    && if lang == Some("es") {
                        tagger.map_or(true, |t| t.get_tags(r).next().is_some())
                    } else {
                        speller.map_or(true, |s| {
                            s.is_known(r) || r.split('-').all(|part| s.is_known(part))
                        })
                    }
            });
            if replacements.is_empty() {
                break;
            }
            let span = Span::from_positions(tokens[start].span().start(), *end);
            out.push(Suggestion::new(
                format!("{}_{}", prefix, crate::text_rules::to_id(&key)),
                message.to_string(),
                span,
                replacements,
            ));
            break;
        }
    }
    out
}

/// LT en `EnglishSpecificCaseRule` (`EN_SPECIFIC_CASE`): proper nouns with a fixed
/// capitalization, listed in specific_case.txt.
pub(crate) fn specific_case(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    if lang != Some("en") {
        return Vec::new();
    }
    let proper = static_ref!(
        std::collections::HashMap<String, &'static str> =
            include_str!("builtin_data/en/specific_case.txt")
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(|l| (l.to_lowercase(), l))
                .collect()
    );
    let longest = proper.keys().map(|k| k.split(' ').count()).max().unwrap_or(0);
    let tokens: Vec<_> = sentence.iter().collect();
    let mut out = Vec::new();
    for start in 0..tokens.len() {
        let mut phrase = String::new();
        for (i, token) in tokens.iter().enumerate().skip(start).take(longest) {
            if i > start {
                phrase.push(' ');
            }
            phrase.push_str(token.word().as_str());
            let fixed: &str = match proper.get(&phrase.to_lowercase()) {
                Some(f) => *f,
                None => continue,
            };
            // no "vitamin C" suggestion at sentence start
            let lowercase_start = !fixed.starts_with(char::is_uppercase);
            if phrase == fixed || phrase == phrase.to_uppercase() || (start == 0 && lowercase_start) {
                continue;
            }
            let message = if fixed.split(' ').all(|w| w.starts_with(char::is_uppercase)) {
                "If the term is a proper noun, use initial capitals."
            } else {
                "If the term is a proper noun, use the suggested capitalization."
            };
            out.push(Suggestion::new(
                "EN_SPECIFIC_CASE".to_string(),
                message.to_string(),
                Span::from_positions(tokens[start].span().start(), token.span().end()),
                vec![fixed.to_string()],
            ));
        }
    }
    out
}

/// LT `AvsAnRule` (`EN_A_VS_AN`): the article before a determiner-tagged "a" or "an" must
/// agree with the sound of the next word.
pub(crate) fn a_vs_an(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    if lang != Some("en") {
        return Vec::new();
    }
    // lowercased, except entries marked "*", which keep their case
    fn load(data: &'static str) -> std::collections::HashSet<String> {
        wordlist(data)
            .into_iter()
            .map(|w| match w.strip_prefix('*') {
                Some(cased) => cased.to_string(),
                None => w.to_lowercase(),
            })
            .collect()
    }
    let det_a = static_ref!(
        std::collections::HashSet<String> = load(include_str!("builtin_data/en/det_a.txt"))
    );
    let det_an = static_ref!(
        std::collections::HashSet<String> = load(include_str!("builtin_data/en/det_an.txt"))
    );
    let tokens: Vec<_> = sentence.iter().collect();

    // whether the word takes "an"; `None` if it can take either or it is not known
    let wants_an = |token: &crate::types::Token| -> Option<bool> {
        let full = token.word().as_str();
        let mut word = full.split(['-', '\'']).next().unwrap_or(full);
        if word.eq_ignore_ascii_case("a") {
            word = full; // "A-levels"
        }
        let word: String = if token.has_space_before() || word != "-" {
            word.chars()
                .filter(|c| *c == 'α' || c.is_ascii_alphanumeric() || ".;,:'".contains(*c))
                .collect()
        } else {
            word.to_string()
        };
        let first = word.chars().next()?;
        let listed = |set: &std::collections::HashSet<String>| {
            set.contains(&word.to_lowercase()) || set.contains(&word)
        };
        match (listed(det_a), listed(det_an)) {
            (true, true) => return None, // "historical"
            (true, false) => return Some(false),
            (false, true) => return Some(true),
            _ => {}
        }
        // abbreviations and mixed case: nobody knows how they are pronounced
        let upper = word == word.to_uppercase();
        let lower = word == word.to_lowercase();
        let capitalized = first.is_uppercase()
            && word.chars().skip(1).all(|c| !c.is_uppercase());
        if upper || (!lower && !capitalized) {
            return None;
        }
        let low = full.to_lowercase();
        let letters = low.chars().all(|c| c.is_ascii_lowercase());
        let starts = |p: &[&str]| p.iter().any(|p| low.len() > p.len() && low.starts_with(p));
        if letters && starts(&["unidentif", "unim", "unin"]) {
            return Some(true);
        }
        let exception = letters
            && (["eu", "one", "uni"].iter().any(|p| low.starts_with(p))
                || ["ur", "us", "ut"]
                    .iter()
                    .any(|p| low.starts_with(p) && low[2..].starts_with(['a', 'e', 'i', 'o', 'u'])));
        Some("aeiou".contains(first.to_ascii_lowercase()) && !exception)
    };

    let mut out = Vec::new();
    let mut determiner: Option<usize> = None;
    for (i, token) in tokens.iter().enumerate() {
        if let Some(prev) = determiner {
            let article = tokens[prev].word().as_str();
            // capitals only count for the first word of the sentence
            let is = |a: &str| article == a || (prev == 0 && article.eq_ignore_ascii_case(a));
            let better = match wants_an(token) {
                Some(true) if is("a") => Some("an"),
                Some(false) if is("an") => Some("a"),
                _ => None,
            };
            if let Some(better) = better {
                let better = if article.starts_with(char::is_uppercase) {
                    better.replacen('a', "A", 1)
                } else {
                    better.to_string()
                };
                let span = tokens[prev].span();
                out.push(Suggestion::new(
                    "EN_A_VS_AN".to_string(),
                    "Use a different article.".to_string(),
                    Span::new(
                        span.start().byte..span.end().byte,
                        span.start().char..span.end().char,
                    ),
                    vec![better],
                ));
            }
        }
        let next_is_word = tokens
            .get(i + 1)
            .map_or(false, |t| t.word().as_str().chars().count() > 1);
        if token.word().tags().iter().any(|d| d.pos().as_str() == "DT") {
            determiner = Some(i);
        } else if !(next_is_word && token.word().as_str().chars().all(|c| "-\"“'‘()[]".contains(c))) {
            determiner = None;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Text-level builtin families (task-4), empirically aligned with the local
// LT 6.5: per-language rule IDs, glue semantics for unpaired brackets
// (brackets separated from words by whitespace are the comma-whitespace
// family's business in most languages), and language-specific comma-/
// bracket-whitespace ids. Probe tables in delta_log (`family_battery`).

struct UnpairedCfg {
    brackets: bool,
    quotes: bool,
    guillemets: bool,
    bracket_id: &'static str,
    quote_id: &'static str,
    /// only fire when the bracket/quote is glued to an adjacent word;
    /// LT's UnpairedBracketsRule ignores whitespace-separated brackets
    /// (then CommaWhitespaceRule fires instead). de/km flag spaced ones.
    glued_only: bool,
    /// replicate LT's GenericUnpairedQuotesRule (TextLevelRule) instead of
    /// the simple odd/even `"" pairing — needed where the language rule
    /// pairs single quotes too and skips POS/NNP/contraction-tagged
    /// apostrophes (en: EN_UNPAIRED_QUOTES)
    lt_generic_quotes: bool,
}

struct TextCfg {
    unp: Option<UnpairedCfg>,
    dbl: &'static str,
    ws: bool,
    /// whitespace before , ; : . ! ?
    comma: &'static str,
    /// whitespace before ) ] }
    comma_close_bracket: &'static str,
    /// whitespace after ( [ {
    comma_open_bracket: &'static str,
}

fn text_cfg(lang: &str) -> Option<TextCfg> {
    let cws = "COMMA_PARENTHESIS_WHITESPACE";
    Some(match lang {
        "es" => TextCfg {
            unp: Some(UnpairedCfg {
                brackets: true,
                quotes: true,
                guillemets: true,
                bracket_id: "ES_UNPAIRED_BRACKETS",
                quote_id: "ES_UNPAIRED_BRACKETS",
                glued_only: true,
                lt_generic_quotes: false,
            }),
            dbl: "DOUBLE_PUNCTUATION",
            ws: true,
            comma: cws,
            comma_close_bracket: cws,
            comma_open_bracket: cws,
        },
        // en has two rules: EN_UNPAIRED_BRACKETS (brackets) and
        // EN_UNPAIRED_QUOTES (straight + typographic quotes, single-quote
        // pairing, POS/NNP/_apostrophe_contraction_ possessive skip —
        // replicates GenericUnpairedQuotesRule with the English overrides)
        "en" => TextCfg {
            unp: Some(UnpairedCfg {
                brackets: true,
                quotes: true,
                guillemets: false,
                bracket_id: "EN_UNPAIRED_BRACKETS",
                quote_id: "EN_UNPAIRED_QUOTES",
                glued_only: true,
                lt_generic_quotes: true,
            }),
            dbl: "DOUBLE_PUNCTUATION",
            ws: true,
            comma: cws,
            comma_close_bracket: cws,
            comma_open_bracket: cws,
        },
        _ => return None,
    })
}

/// LT `DoublePunctuationRule` family (ids vary per language).
pub(crate) fn double_punctuation(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    let lang = match lang {
        Some(l) => l,
        _ => return Vec::new(),
    };
    let cfg = match text_cfg(lang) {
        Some(c) if !c.dbl.is_empty() => c,
        _ => return Vec::new(),
    };
    let tokens: Vec<_> = sentence.iter().collect();
    if matches!(lang, "es" | "en") {
        return double_punctuation_es_en(&tokens, cfg.dbl);
    }
    let mut out = Vec::new();
    for i in 1..tokens.len() {
        let token = tokens[i].word().as_str();
        let prev = tokens[i - 1].word().as_str();
        let prev_prev = if i >= 2 {
            tokens[i - 2].word().as_str()
        } else {
            ""
        };
        let next = tokens.get(i + 1).map(|t| t.word().as_str()).unwrap_or("");
        let flagged = match token {
            "," | ";" => token == prev,
            "." if prev == "." => {
                // "..." and longer runs of dots are an ellipsis
                !(prev_prev == "." || next == ".")
            }
            _ => false,
        };
        if !flagged {
            continue;
        }
        // numeric contexts like "1.2" / "1,000": never flag next to digits
        let prev_prev_digit = prev_prev.chars().any(|c| c.is_ascii_digit());
        let next_digit = next.chars().any(|c| c.is_ascii_digit());
        if prev_prev_digit || next_digit {
            continue;
        }
        let start = tokens[i - 1].span().start();
        let end = tokens[i].span().end();
        out.push(Suggestion::new(
            cfg.dbl.to_string(),
            "Double punctuation.".to_string(),
            Span::new(start.byte..end.byte, start.char..end.char),
            vec![token.to_string()],
        ));
    }
    out
}

/// LT `DoublePunctuationRule`: exactly two dots or two commas.
fn double_punctuation_es_en(tokens: &[&crate::types::Token], id: &str) -> Vec<Suggestion> {
    let word = |k: usize| tokens.get(k).map_or("", |t| t.word().as_str());
    let mut out = Vec::new();
    let (mut dots, mut commas) = (0, 0);
    for i in 0..tokens.len() {
        match word(i) {
            "." => {
                dots += 1;
                commas = 0;
            }
            "," => {
                commas += 1;
                dots = 0;
            }
            _ => {
                dots = 0;
                commas = 0;
                continue;
            }
        }
        // not after "?.." and not in Unix or Windows paths
        let double_dot = dots == 2
            && !matches!(word(i + 1), "." | "\u{2026}" | "/" | "\\")
            && !(i >= 2 && matches!(word(i - 2), "?" | "!" | "\u{2026}" | "."));
        let double_comma = commas == 2 && word(i + 1) != ",";
        if i == 0 || !(double_dot || double_comma) {
            continue;
        }
        dots = 0;
        commas = 0;
        let start = tokens[i - 1].span();
        let end = tokens[i].span().end();
        out.push(Suggestion::new(
            id.to_string(),
            "Double punctuation.".to_string(),
            Span::new(start.start().byte..end.byte, start.start().char..end.char),
            if double_dot {
                vec![".".to_string(), "\u{2026}".to_string()]
            } else {
                vec![",".to_string()]
            },
        ));
    }
    out
}

/// Sentence text between two token byte offsets. Those count from the start of the
/// whole input, `sentence.text()` from the start of the sentence. Empty if the range
/// is outside the sentence or cuts a character.
fn slice<'t>(sentence: &Sentence<'t>, from: usize, to: usize) -> &'t str {
    let base = sentence.span().start().byte;
    match (from.checked_sub(base), to.checked_sub(base)) {
        (Some(from), Some(to)) => sentence.text().get(from..to).unwrap_or(""),
        _ => "",
    }
}

/// A token of LT's `getTokens()`: a word or one whitespace character.
struct GapToken<'a> {
    text: &'a str,
    span: Span,
    word: Option<&'a crate::types::Token<'a>>,
}

impl GapToken<'_> {
    fn is_white(&self) -> bool {
        self.word.is_none()
    }

    fn is_linebreak(&self) -> bool {
        matches!(self.text, "\n" | "\r")
    }
}

/// The tokens of a sentence with the whitespace between and after them, as LT rules that
/// look at whitespace see them. The tokenizer keeps no whitespace tokens.
fn with_whitespace<'a>(sentence: &'a Sentence<'a>) -> Vec<GapToken<'a>> {
    let mut out = Vec::new();
    let tokens: Vec<_> = sentence.iter().collect();
    let end = sentence.span().start().byte + sentence.text().len();
    for (i, token) in tokens.iter().enumerate() {
        out.push(GapToken {
            text: token.word().as_str(),
            span: token.span().clone(),
            word: Some(*token),
        });
        let from = token.span().end();
        let to = tokens.get(i + 1).map_or(end, |next| next.span().start().byte);
        for (n, (at, c)) in slice(sentence, from.byte, to)
            .char_indices()
            .take_while(|(_, c)| c.is_whitespace())
            .enumerate()
        {
            let (byte, char) = (from.byte + at, from.char + n);
            out.push(GapToken {
                text: slice(sentence, byte, byte + c.len_utf8()),
                span: Span::new(byte..byte + c.len_utf8(), char..char + 1),
                word: None,
            });
        }
    }
    out
}

/// The span from the start of `from` to the end of `to`.
fn cover(from: &GapToken, to: &GapToken) -> Span {
    Span::new(
        from.span.start().byte..to.span.end().byte,
        from.span.start().char..to.span.end().char,
    )
}

/// LT `MultipleWhitespaceRule` (id `WHITESPACE_RULE`): two or more whitespace characters in
/// a row, also at the end of the sentence. Indentation after a line break is allowed.
pub(crate) fn multiple_whitespace(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    let cfg = match lang.map_or_else(|| None, |l| text_cfg(l)) {
        Some(c) if c.ws => c,
        _ => return Vec::new(),
    };
    let tokens = with_whitespace(sentence);
    let removable = |t: &GapToken| t.is_white() && !t.is_linebreak() && t.text != "\t";
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let run = tokens[i + 1..].iter().take_while(|t| removable(t)).count();
        if tokens[i].is_linebreak() {
            i += run;
        } else if tokens[i].is_white() {
            if run > 0 {
                out.push(Suggestion::new(
                    "WHITESPACE_RULE".to_string(),
                    "Multiple whitespace.".to_string(),
                    cover(&tokens[i], &tokens[i + run]),
                    vec![tokens[i].text.to_string()],
                ));
            }
            i += run;
        }
        i += 1;
    }
    out
}

/// LT `CommaWhitespaceRule` family: whitespace directly before closing
/// punctuation / after opening punctuation. Ids vary per language
/// (SPACE_BEFORE_PUNCTUATION for gl, SPACE_BEFORE_PUNCTUATION2 for pt,
/// ARABIC_SC_WHITESPACE for brackets in ar) and some languages check only
/// a subset of the positions.
/// LT's `CommaWhitespaceRule`, which en and es use as it is.
fn comma_whitespace_java(sentence: &Sentence, id: &'static str) -> Vec<Suggestion> {
    let file_extension = static_ref!(
        Regex = Regex::new(r"\A(?:[a-z]{3,4}|[A-Z]{3,4}|ai|mp[34]|MP[34])(?:-.+)?\z".to_string())
    );
    let domain =
        static_ref!(Regex = Regex::new(r"\A(?i:com|org|net|int|edu|gov|mil|[a-z]{2})\z".to_string()));
    let tokens = with_whitespace(sentence);
    let text = |i: usize| tokens.get(i).map_or("", |t| t.text);
    let is_quote = |w: &str| matches!(w, "'" | "\"" | "’" | "”" | "“" | "«" | "»");
    let has_digit = |w: &str| w.chars().any(|c| c.is_ascii_digit());

    let mut out = Vec::new();
    for i in 1..tokens.len() {
        let token = &tokens[i];
        // disambiguation rules immunize ". . ." and the like
        if token.word.map_or(false, |word| is_immunized(word)) {
            continue;
        }
        let (w, prev, next) = (token.text, text(i - 1), text(i + 1));
        let prev_prev = if i > 1 { text(i - 2) } else { "" };
        let mut from = i - 1;
        let replacements = if token.is_white() && prev.starts_with('(') {
            vec![prev.to_string()]
        } else if token.is_white() && is_quote(prev) && prev_prev == " " {
            from = i - 2;
            vec![format!("{} ", prev), format!(" {}", prev)]
        } else if !token.is_white()
            && prev == ","
            && !is_quote(w)
            && !matches!(w, "-" | ",")
            && !has_digit(prev_prev)
            && !has_digit(w)
            && prev_prev != ","
        {
            vec![format!(", {}", w)]
        } else if !tokens[i - 1].is_white() {
            continue;
        } else if w.starts_with(')') {
            vec![w.to_string()]
        } else if w == "," && next != "," {
            let glued = tokens.get(i + 1).map_or(false, |t| !t.is_white());
            vec![if glued { ", " } else { "," }.to_string()]
        } else if w == "." {
            let proper_noun = token.word.map_or(false, |word| {
                word.word().tags().iter().any(|t| {
                    let tag = t.pos().as_str();
                    tag == "NNP" || tag.starts_with("NP") || tag == "NNPS"
                })
            });
            // ".5", an ellipsis, "./validate.sh"
            let number = next.starts_with(|c: char| c == '.' || c.is_ascii_digit());
            let command = next == "/"
                && !text(i + 2).is_empty()
                && text(i + 2).chars().all(|c| c.is_ascii_alphabetic());
            if proper_noun
                || number
                || command
                || domain.is_match(next)
                || file_extension.is_match(next)
            {
                continue;
            }
            vec![".".to_string()]
        } else {
            continue;
        };
        out.push(Suggestion::new(
            id.to_string(),
            "Whitespace.".to_string(),
            cover(&tokens[from], token),
            replacements,
        ));
    }
    out
}

/// LT's `SentenceWhitespaceRule` as English uses it (two spaces are allowed): a sentence glued
/// to the one before, and longer runs of spaces after a full stop inside a sentence.
pub(crate) fn sentence_whitespace(sentences: &[Sentence]) -> Vec<Suggestion> {
    const ID: &str = "SENTENCE_WHITESPACE";
    let mut out = Vec::new();
    let mut glued = false;
    for sentence in sentences {
        let tokens = with_whitespace(sentence);
        if let (true, Some(first)) = (glued, tokens.first()) {
            out.push(Suggestion::new(
                ID.to_string(),
                "Add a space between sentences.".to_string(),
                first.span.clone(),
                vec![format!(" {}", first.text)],
            ));
        }
        glued = tokens.last().map_or(false, |last| !last.is_white());
        let mut end = 0;
        while end < tokens.len() {
            let start = end;
            end += tokens[start..].iter().take_while(|t| t.text == " ").count();
            if end - start > 2
                && end < tokens.len()
                && !tokens[end].is_white()
                && start > 0
                && matches!(tokens[start - 1].text, "." | "!" | "?")
            {
                out.push(Suggestion::new(
                    ID.to_string(),
                    "Possible typo: you repeated a whitespace".to_string(),
                    cover(&tokens[start], &tokens[end - 1]),
                    vec![" ".to_string()],
                ));
            }
            end += 1;
        }
    }
    out
}

pub(crate) fn comma_parenthesis_whitespace(
    sentence: &Sentence,
    lang: Option<&str>,
) -> Vec<Suggestion> {
    let cfg = match lang.map_or_else(|| None, |l| text_cfg(l)) {
        Some(c) => c,
        None => return Vec::new(),
    };
    if matches!(lang, Some("en" | "es")) {
        // en and es use the base LT CommaWhitespaceRule verbatim
        return comma_whitespace_java(sentence, cfg.comma);
    }
    let tokens: Vec<_> = sentence.iter().collect();
    let text = sentence.text();
    let mut out = Vec::new();
    for i in 0..tokens.len().saturating_sub(1) {
        let bs = tokens[i].span().end().byte;
        let be = tokens[i + 1].span().start().byte;
        let gap = slice(sentence, bs, be);
        if gap.is_empty() || !gap.chars().all(char::is_whitespace) || gap.contains('\n') {
            continue;
        }
        let cs = tokens[i].span().end().char;
        let ce = tokens[i + 1].span().start().char;
        let prev_word = tokens[i].word().as_str();
        let next_word = tokens[i + 1].word().as_str();
        // whitespace directly before closing punctuation
        let basic = next_word.starts_with(',')
            || next_word.starts_with(';')
            || next_word.starts_with(':')
            || next_word.starts_with('.')
            || next_word.starts_with('!')
            || next_word.starts_with('?');
        let close_bracket =
            next_word.starts_with(')') || next_word.starts_with(']') || next_word.starts_with('}');
        // whitespace directly after an opening bracket
        let open_bracket = prev_word == "(" || prev_word == "[" || prev_word == "{";
        let (id, replacement) = if basic && !cfg.comma.is_empty() {
            (cfg.comma, vec![next_word.chars().take(1).collect()])
        } else if close_bracket && !cfg.comma_close_bracket.is_empty() {
            (cfg.comma_close_bracket, vec![")".to_string()])
        } else if open_bracket && !cfg.comma_open_bracket.is_empty() {
            (cfg.comma_open_bracket, Vec::new())
        } else {
            continue;
        };
        out.push(Suggestion::new(
            id.to_string(),
            "Probable falta de espacio.".to_string(),
            Span::new(bs..be, cs..ce),
            replacement,
        ));
    }
    out
}

/// LT `*UnpairedBracketsRule` families: unmatched (), [], {} (and straight
/// double quotes where the language pairs them). Per-language ids, and the
/// glue rule: in most languages the bracket must be attached to a word —
/// whitespace-separated brackets are flagged by the comma-whitespace family
/// instead. de and km flag spaced brackets themselves.
/// LT GenericUnpairedQuotesRule (TextLevelRule) + EnglishUnpairedQuotesRule
/// overrides, per-sentence form. Pairs quotes per symbol (“"", '"", '"", '‘‘)
/// and skips apostrophes whose token carries POS / NNP /
/// _apostrophe_contraction_ (possessives, contractions, proper nouns get
/// those tags from the disambiguation pass). Verbatim port of the Java
/// control flow incl. the inch-quote heuristic and lastApostropheSymbol.
/// LT `GenericUnpairedBracketsRule` + `SpanishUnpairedBracketsRule`
/// overrides (ES_UNPAIRED_BRACKETS): symbols [ ( { “ « " ' ‘ / ] ) } ” » " ' ’,
/// stack pairing with ambiguous-symbol whitespace/special-case rules,
/// Spanish exceptions (apostrophe postags, Saxon s, degrees º/°, initial »,
/// `)` after a word without opener), bibliographic `)` exceptions, the
/// symmetric-middle case, `a) item` list suppression, opener flagging only
/// when the sentence ends ./?! and move-symbol suggestions. Per-sentence
/// (LT pairs across the whole paragraph — documented divergence for
/// multi-sentence texts).
fn generic_unpaired_brackets_es(tokens: &[&crate::types::Token], text: &str, cfg: &UnpairedCfg) -> Vec<Suggestion> {
    const STARTS: [&str; 8] = ["[", "(", "{", "\u{201c}", "\u{ab}", "\"", "'", "\u{2018}"];
    const ENDS: [&str; 8] = ["]", ")", "}", "\u{201d}", "\u{bb}", "\"", "'", "\u{2019}",
    ];
    let numerals = |w: &str| -> bool {
        // (?i)\d{1,2}?[a-z']*|M*(D?C{0,3}|C[DM])(L?X{0,3}|X[LC])(V?I{0,3}|I[VX])$
        // evaluated as a full match; ported via the regex crate
use std::sync::OnceLock;
        use crate::utils::regex::Regex as PortRegex;
        static RE: OnceLock<PortRegex> = OnceLock::new();
        let re = RE.get_or_init(|| PortRegex::new(
            r"(?i)^(?:\d{1,2}?[a-z']*|M*(?:D?C{0,3}|C[DM])(?:L?X{0,3}|X[LC])(?:V?I{0,3}|I[VX]))$".to_string()));
        re.is_match(w)
    };
    let number = |w: &str| -> bool {
        // \d[\d., ]+\d|\d{1,2} full match
        let d = w.chars().all(|c| c.is_ascii_digit());
        if d && w.chars().count() <= 2 && !w.is_empty() {
            return true;
        }
        let cs: Vec<char> = w.chars().collect();
        cs.len() >= 3
            && cs.first().map_or(false, |c| c.is_ascii_digit())
            && cs.last().map_or(false, |c| c.is_ascii_digit())
            && cs[1..cs.len() - 1].iter().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' '))
    };
    let ascii_punct = |w: &str| -> bool {
        !w.is_empty() && w.chars().all(|c| c.is_ascii_punctuation())
    };
    // [\p{Punct}…–—] full token
    let punctuation = |w: &str| -> bool {
        !w.is_empty()
            && w.chars().all(|c| c.is_ascii_punctuation() || matches!(c, '\u{2026}' | '\u{2013}' | '\u{2014}'))
    };
    // [ldmnstLDMNST]'|[–—\p{Punct}&&[^.]] full token
    let punct_no_dot = |w: &str| -> bool {
        if w.is_empty() {
            return false;
        }
        if matches!(w, "\u{2013}" | "\u{2014}") {
            return true;
        }
        let b = w.as_bytes();
        if b.len() == 2 && b[1] == b'\'' && b"ldmnstLDMNST".contains(&b[0]) {
            return true;
        }
        w.chars().all(|c| c.is_ascii_punctuation() && c != '.')
    };
    // stack entries: (token index, is_opening, symbol)
    let mut stack: Vec<(usize, bool, &'static str)> = Vec::new();
    for m in 0..tokens.len() {
        let w = tokens[m].word().as_str();
        for j in 0..STARTS.len() {
            if w != STARTS[j] && w != ENDS[j] {
                continue;
            }
            let ambiguous = STARTS[j] == ENDS[j];
            let preceded_by_ws = if ambiguous {
                m == 0
                    || space_before(tokens, m)
                    || (m > 0 && (punct_no_dot(tokens[m - 1].word().as_str()) || STARTS.contains(&tokens[m - 1].word().as_str())))
            } else {
                true
            };
            let special_case = if ambiguous && m + 1 < tokens.len() {
                let next = tokens[m + 1].word().as_str();
                space_before(tokens, m + 1)
                    || punctuation(next)
                    || ENDS.contains(&next)
                    || (m > 0 && tokens[m - 1].word().as_str().ends_with('-'))
                    || next.starts_with('-')
                    || next == "s"
            } else {
                // non-ambiguous end symbols are always closing candidates
                // (LT getSpecialCase only restricts ambiguous symbols)
                !ambiguous || m + 1 >= tokens.len()
            };
            // Spanish isNoException overrides
            let no_exception = {
                let mut ok = true;
                // base class smileys / URL paren
                if m > 0 {
                    let prev = tokens[m - 1].word().as_str();
                    if prev.starts_with("http://") || prev.starts_with("https://") {
                        if prev.contains('(') {
                            ok = false;
                        }
                    }
                    if m >= 2 {
                        let pp = tokens[m - 2].word().as_str();
                        let p = prev;
                        if pp == ":" && p == "-" && (w == ")" || w == "(") {
                            ok = false;
                        }
                        if pp == ";" && p == "-" && (w == ")" || w == "(") {
                            ok = false;
                        }
                    }
                    if (prev == ":" || prev == ";") && !space_before(tokens, m) && (w == ")" || w == "(") {
                        ok = false;
                    }
                }
                // apostrophe with noun/adjective postag
                if (w == "'" || w == "\u{2019}")
                    && tokens[m]
                        .word()
                        .tags()
                        .iter()
                        .any(|t| {
                            let p = t.pos().as_str();
                            p.starts_with('N') || p.starts_with('A') || p == "_allow_apostrophe"
                        })
                {
                    ok = false;
                }
                // Saxon genitive 's
                if m + 1 < tokens.len() && (w == "'" || w == "\u{2019}") && tokens[m + 1].word().as_str().eq_ignore_ascii_case("s") {
                    ok = false;
                }
                // degrees/minutes/seconds "12' 34\""
                if (w == "\"" || w == "'")
                    && m > 0
                    && !space_before(tokens, m)
                    && number(tokens[m - 1].word().as_str())
                    && ((m > 1 && (tokens[m - 2].word().as_str().contains('\u{ba}') || tokens[m - 2].word().as_str().contains('\u{b0}')))
                        || (m > 3 && (tokens[m - 4].word().as_str().contains('\u{ba}') || tokens[m - 4].word().as_str().contains('\u{b0}'))))
                {
                    ok = false;
                }
                // » as first token
                if m == 0 && w == "\u{bb}" {
                    ok = false;
                }
                // ) after a plain word without an opener
                if m > 0 && w == ")" {
                    let mut has_opener = false;
                    let mut k = 1usize;
                    while m >= k {
                        let t = tokens[m - k].word().as_str();
                        if t == ")" {
                            break;
                        }
                        if t == "(" {
                            has_opener = true;
                            break;
                        }
                        k += 1;
                    }
                    if !has_opener {
                        let prev = tokens[m - 1].word().as_str();
                        if prev.len() == 1 && prev.chars().all(|c| c.is_ascii_alphabetic())
                            || prev.chars().all(|c| c.is_ascii_digit()) && !prev.is_empty()
                        {
                            ok = false;
                        }
                    }
                }
                ok
            };
            // opening
            if no_exception && preceded_by_ws && w == STARTS[j] {
                stack.push((m, true, STARTS[j]));
                break;
            }
            // closing (special case or last token of the sentence)
            let is_sentence_end = m + 1 >= tokens.len();
            if no_exception && (special_case || is_sentence_end) && w == ENDS[j] {
                // bibliographic (2014). exception
                let numeral_paren = (m > 1
                    && ENDS[j] == ")"
                    && (m == 2 || space_before(tokens, m - 2))
                    && tokens[m - 1].word().as_str() == "."
                    && numerals(tokens[m - 2].word().as_str())
                    && !(stack.last().map_or(false, |(_, _, s)| *s == "(")))
                    || (m > 0
                        && ENDS[j] == ")"
                        && numerals(tokens[m - 1].word().as_str())
                        && !(stack.last().map_or(false, |(_, _, s)| *s == "(")));
                if numeral_paren {
                    break;
                }
                match stack.last() {
                    None => {
                        stack.push((m, false, ENDS[j]));
                        break;
                    }
                    Some((_, _, s)) if *s == STARTS[j] => {
                        stack.pop();
                        break;
                    }
                    Some(_) => {
                        // every es end symbol is unique in ENDS
                        stack.push((m, false, ENDS[j]));
                        break;
                    }
                }
            }
            // pure end symbol not in special position: nothing (kept for the
            // ambiguous fallthrough — LT only handles the branches above)
            break;
        }
    }
    // symmetric odd stack (({"}) — flag only the middle symbol
    let mut flagged: Vec<(usize, bool, &'static str)> = Vec::new();
    if stack.len() > 2 && stack.len() % 2 == 1 {
        let mut symmetric = true;
        let n = stack.len();
        for i in 0..n / 2 {
            let s_start = stack[i].2;
            let s_end = stack[n - 1 - i].2;
            if STARTS.iter().position(|s| *s == s_start) != ENDS.iter().position(|s| *s == s_end) {
                symmetric = false;
                break;
            }
        }
        if symmetric {
            flagged.push(stack[stack.len() / 2]);
        } else {
            flagged.extend(stack.iter().cloned());
        }
    } else {
        flagged.extend(stack.iter().cloned());
    }
    let ends_like_sentence = {
        let t = text.trim_end();
        t.ends_with('.') || t.ends_with('?') || t.ends_with('!')
    };
    let base = tokens.first().map_or(0, |t| t.span().start().byte);
    // the bracket at byte `sb` with the `back` bytes before it
    let around = |sb: usize, back: usize| {
        sb.checked_sub(base + back)
            .and_then(|from| text.get(from..from + back + 1))
            .unwrap_or("")
    };
    let mut out: Vec<Suggestion> = Vec::new();
    // dedup: a closing match right after its opener match removes it
    let mut rule_match_stack: Vec<(usize, &'static str, bool)> = Vec::new(); // (out idx, symbol, is_open)
    for (m, is_open, sym) in flagged {
        if !is_open || ends_like_sentence {
            // list-item suppression: a) / \nb)
            let sb = tokens[m].span().start().byte;
            if sym == ")" && sb >= 1 {
                let ctx1 = around(sb, 1);
                let bad1 = ctx1.len() == 2 && ctx1.chars().next().map_or(false, |c| c.is_ascii_alphabetic());
                let bad2 = sb >= 2 && {
                    let ctx2 = around(sb, 2);
                    ctx2.starts_with('\n')
                        && ctx2.chars().nth(1).map_or(false, |c| c.is_ascii_alphabetic())
                };
                if bad1 || bad2 {
                    continue;
                }
            }
            // createMatch dedup
            let end_idx = ENDS.iter().position(|s| *s == sym);
            let mut removed = false;
            if let Some(ei) = end_idx {
                if let Some(&(idx, top_sym, _)) = rule_match_stack.last() {
                    if top_sym == STARTS[ei] && idx < out.len() {
                        out.remove(idx);
                        rule_match_stack.pop();
                        // pop indices above idx
                        for e in rule_match_stack.iter_mut() {
                            if e.0 > idx {
                                e.0 -= 1;
                            }
                        }
                        removed = true;
                    }
                }
            }
            if !removed {
                let other = ENDS
                    .iter()
                    .position(|s| *s == sym)
                    .map(|i| STARTS[i])
                    .or_else(|| STARTS.iter().position(|s| *s == sym).map(|i| ENDS[i]))
                    .unwrap_or(sym);
                let repl = if is_open {
                    vec![format!("{}{}", sym, other), String::new()]
                } else {
                    vec![format!("{}{}", other, sym), String::new()]
                };
                let start = tokens[m].span().start();
                let end = tokens[m].span().end();
                rule_match_stack.push((out.len(), sym, is_open));
                out.push(Suggestion::new(
                    cfg.bracket_id.to_string(),
                    "Unpaired bracket.".to_string(),
                    Span::new(start.byte..end.byte, start.char..end.char),
                    repl,
                ));
            }
        }
    }
    out
}

/// Whether a quote follows a digit, as in `30"`.
fn has_inch(text: &str) -> bool {
    let mut pairs = text.as_bytes().windows(2);
    pairs.any(|p| p[0].is_ascii_digit() && p[1] == b'"')
}

/// `inch` tells whether the sentence of each token [has_inch].
fn generic_unpaired_quotes(
    tokens: &[&crate::types::Token],
    inch: &[bool],
    cfg: &UnpairedCfg,
) -> Vec<Suggestion> {
    const STARTS: [&str; 4] = ["\u{201c}", "\"", "'", "\u{2018}"]; // “ " ‘
    const ENDS: [&str; 4] = ["\u{201d}", "\"", "'", "\u{2019}"]; //   ” " ’

    let tagged = |i: usize| -> bool {
        tokens[i]
            .word()
            .tags()
            .iter()
            .any(|t| matches!(t.pos().as_str(), "POS" | "NNP" | "_apostrophe_contraction_"))
    };
    // English overrides: tagged => NOT (not-apostrophe) => treated as an
    // apostrophe; untagged => a regular quote symbol
    let is_not_beginning_apostrophe = |i: usize| !tagged(i);
    let is_not_ending_apostrophe = |i: usize| !tagged(i);
    let punctuation_like = |w: &str| -> bool {
        // [\p{Punct}…–—&&[^"'_]]
        w.chars().all(|c| {
            c.is_ascii_punctuation()
                && c != '"'
                && c != '\''
                && c != '_'
                || matches!(c, '…' | '–' | '—')
        }) && !w.is_empty()
    };
    let is_not_quote = |i: usize, j: usize| -> bool {
        // (a) standalone: (sentence start or whitespace before) AND
        //     (last token or whitespace before the next one)
        let before_ok = i == 0 || space_before(tokens, i);
        let after_ok = i + 1 >= tokens.len() || space_before(tokens, i + 1);
        if before_ok && after_ok {
            return true;
        }
        // (b) punct-quote-punct chains for ambiguous symbols: ("'")
        if ENDS[j] == STARTS[j]
            && i + 1 < tokens.len()
            && i > 0
            && !space_before(tokens, i)
            && !space_before(tokens, i + 1)
            && punctuation_like(tokens[i - 1].word().as_str())
            && tokens[i + 1].word().as_str() != "."
            && punctuation_like(tokens[i + 1].word().as_str())
        {
            return true;
        }
        false
    };

    let punctuation_marks = |w: &str| matches!(w, "?" | "." | "!" | ",");
    let mut out: Vec<Suggestion> = Vec::new();
    // only other opening symbols between this one and a space or the start
    let is_start_symbol_before = |w: &str, i: usize| -> bool {
        for j in (0..i).rev() {
            let before = tokens[j].word().as_str();
            if w == before || !STARTS.contains(&before) {
                return false;
            }
            if j == 0 || space_before(tokens, j) {
                return true;
            }
        }
        true
    };
    let mut openers: Vec<(usize, &'static str)> = Vec::new();
    let mut last_apos: Option<&'static str> = None;
    let mut was_inch = false;

    let flag = |out: &mut Vec<Suggestion>, i: usize| {
        let start = tokens[i].span().start();
        let end = tokens[i].span().end();
        out.push(Suggestion::new(
            cfg.quote_id.to_string(),
            "Unpaired quote.".to_string(),
            Span::new(start.byte..end.byte, start.char..end.char),
            Vec::new(),
        ));
    };
    // removeAllOpenInnerQuotes: flag+drop openers strictly after `index`
    let remove_inner =
        |openers: &mut Vec<(usize, &'static str)>, out: &mut Vec<Suggestion>, index: isize| {
            let mut i = openers.len() as isize - 1;
            while i > index {
                let ti = openers[i as usize].0;
                flag(out, ti);
                openers.remove(i as usize);
                i -= 1;
            }
        };

    for i in 0..tokens.len() {
        let w = tokens[i].word().as_str();
        let start_j = STARTS.iter().position(|s| *s == w);
        let end_j = ENDS.iter().position(|s| *s == w);
        let has_open_same = |sym: &str| openers.iter().any(|(_, s)| *s == sym);
        let is_opener = start_j.map_or(false, |j| {
            if is_not_quote(i, j) {
                return false;
            }
            if ENDS.contains(&STARTS[j]) {
                // ambiguous symbol (" or ') — opener iff glued to punct / after
                // sentence start / whitespace / start-symbol-before (LT tail)
                (i == 0)
                    || space_before(tokens, i)
                    || (i + 1 < tokens.len()
                        && !space_before(tokens, i + 1)
                        && ((!punctuation_marks(tokens[i + 1].word().as_str())
                            && punctuation_like(tokens[i - 1].word().as_str()))
                            || tokens[i - 1].word().as_str().ends_with('-')))
                    || is_start_symbol_before(w, i)
            } else {
                // pure start symbol (\u{201c} / \u{2018}) always opens
                true
            }
        });
        let is_closer = end_j.map_or(false, |j| {
            // LT: isNotQuote && isNotOpenSymbol -> not a closer.
            // isNotOpenSymbol is only restrictive for ambiguous symbols.
            let not_open_symbol =
                !(ENDS[j] == STARTS[j] && has_open_same(ENDS[j]));
            !(is_not_quote(i, j) && not_open_symbol)
        });
        if is_opener {
            let j = start_j.unwrap();
            if !is_not_beginning_apostrophe(i) {
                last_apos = Some(STARTS[j]);
                continue;
            }
            if STARTS[j] == "\"" {
                was_inch = false;
            }
            if last_apos == Some(STARTS[j]) {
                last_apos = None;
            }
            if let Some(pos) = openers.iter().position(|(_, s)| *s == STARTS[j]) {
                remove_inner(&mut openers, &mut out, pos as isize - 1);
            }
            openers.push((i, STARTS[j]));
        } else if is_closer {
            let j = end_j.unwrap();
            if !is_not_beginning_apostrophe(i) {
                last_apos = Some(ENDS[j]);
                continue;
            }
            let is_inch_symb = ENDS[j] == "\"";
            let is_inch = is_inch_symb && inch[i];
            let start_symbol = STARTS[j];
            if let Some(pos) = openers.iter().position(|(_, s)| *s == start_symbol) {
                remove_inner(&mut openers, &mut out, pos as isize);
                openers.remove(pos);
                if last_apos == Some(start_symbol) {
                    last_apos = None;
                }
                if is_inch {
                    was_inch = true;
                }
            } else if is_not_ending_apostrophe(i) {
                if !is_inch && (!is_inch_symb || !was_inch) {
                    if last_apos != Some(ENDS[j]) {
                        flag(&mut out, i);
                    } else {
                        last_apos = None;
                    }
                } else {
                    was_inch = false;
                }
            }
        }
    }
    remove_inner(&mut openers, &mut out, -1);
    out
}

/// LT `EnglishUnpairedBracketsRule`, that is `GenericUnpairedBracketsRule` over `[ ( {`.
/// LT runs it on the whole text; this one sees a sentence at a time.
fn unpaired_brackets_en(tokens: &[&crate::types::Token], text: &str, id: &str) -> Vec<Suggestion> {
    const STARTS: [&str; 3] = ["[", "(", "{"];
    const ENDS: [&str; 3] = ["]", ")", "}"];
    // Java's NUMERALS_EN: "1", "iv" and, as it allows letters, any plain word
    let numeral = static_ref!(
        Regex = Regex::new(
            r"\A(?:(?i:\d{1,2}?[a-z']*)|(?i:M*(D?C{0,3}|C[DM])(L?X{0,3}|X[LC])(V?I{0,3}|I[VX])))\z"
                .to_string()
        )
    );
    let word = |k: usize| tokens[k].word().as_str();
    let mut stack: Vec<(&str, usize)> = Vec::new();
    for k in 0..tokens.len() {
        let w = word(k);
        let start = STARTS.iter().position(|s| *s == w);
        let end = ENDS.iter().position(|s| *s == w);
        if start.is_none() && end.is_none() {
            continue;
        }
        if k > 0 && word(k - 1).starts_with("http") && word(k - 1).contains('(') {
            continue;
        }
        // smileys ":-)", ";("
        let round = w == "(" || w == ")";
        let eyes = |i: usize| word(i) == ":" || word(i) == ";";
        if round
            && ((k >= 2 && eyes(k - 2) && word(k - 1) == "-")
                || (k >= 1 && eyes(k - 1) && !space_before(tokens, k)))
        {
            continue;
        }
        if start.is_some() {
            stack.push((w, k));
            continue;
        }
        let open_round = stack.last().map_or(false, |(s, _)| *s == "(");
        // list items: "a)", "1.)"
        let item = w == ")"
            && !open_round
            && ((k > 1
                && (k == 2 || space_before(tokens, k - 2))
                && word(k - 1) == "."
                && numeral.is_match(word(k - 2)))
                || (k > 0 && numeral.is_match(word(k - 1))));
        if item {
            continue;
        }
        if stack.last().map_or(false, |(s, _)| Some(*s) == end.map(|j| STARTS[j])) {
            stack.pop();
        } else {
            stack.push((w, k));
        }
    }

    let n = stack.len();
    let pair = |w: &str, list: &[&str; 3]| list.iter().position(|s| *s == w);
    let middle_only = n > 2
        && n % 2 == 1
        && stack[..n / 2]
            .iter()
            .all(|(w, _)| pair(w, &STARTS) == pair(stack[n - 1].0, &ENDS));
    let real_end = text.trim().ends_with(['.', '?', '!']);
    let flagged: Vec<usize> = if middle_only {
        vec![stack[n / 2].1]
    } else {
        stack
            .iter()
            .filter(|(w, _)| pair(w, &ENDS).is_some() || real_end)
            .map(|(_, k)| *k)
            .collect()
    };
    flagged
        .into_iter()
        // "a)" at the start of the text or of a line
        .filter(|&k| {
            let text = text.as_bytes();
            let at = tokens[k].span().start().byte - tokens.first().map_or(0, |t| t.span().start().byte);
            let item = |i: usize| text[i].is_ascii_alphabetic() && word(k) == ")";
            !((at == 1 && item(0)) || (at >= 2 && text[at - 2] == b'\n' && item(at - 1)))
        })
        .map(|k| {
            let span = tokens[k].span();
            Suggestion::new(
                id.to_string(),
                "Unpaired bracket.".to_string(),
                Span::new(
                    span.start().byte..span.end().byte,
                    span.start().char..span.end().char,
                ),
                Vec::new(),
            )
        })
        .collect()
}

/// Whether there is a gap before token `i`. Unlike `has_space_before`, this also sees the
/// space between two sentences.
fn space_before(tokens: &[&crate::types::Token], i: usize) -> bool {
    i > 0 && tokens[i].span().start().byte > tokens[i - 1].span().end().byte
}

/// Brackets and quotes of English and Spanish. LT pairs them over the whole text, so a
/// quotation may run across sentences. `text` begins at byte `base` of the checked input.
pub(crate) fn unpaired_in_text(
    sentences: &[Sentence],
    text: &str,
    base: usize,
    lang: &str,
) -> Vec<Suggestion> {
    let tokens: Vec<_> = sentences.iter().flat_map(|s| s.iter()).collect();
    let cfg = match text_cfg(lang).and_then(|c| c.unp) {
        Some(cfg) => cfg,
        None => return Vec::new(),
    };
    let start = tokens.first().map_or(base, |t| t.span().start().byte);
    let text = &text[start - base..];
    match lang {
        "es" => generic_unpaired_brackets_es(&tokens, text, &cfg),
        "en" => {
            let inch: Vec<bool> = sentences
                .iter()
                .flat_map(|s| std::iter::repeat(has_inch(s.text())).take(s.iter().count()))
                .collect();
            let mut out = generic_unpaired_quotes(&tokens, &inch, &cfg);
            out.extend(unpaired_brackets_en(&tokens, text, cfg.bracket_id));
            out
        }
        _ => Vec::new(),
    }
}

pub(crate) fn unpaired_brackets(sentence: &Sentence, lang: Option<&str>) -> Vec<Suggestion> {
    let cfg = match lang.map_or_else(|| None, |l| text_cfg(l)) {
        Some(c) => c,
        None => return Vec::new(),
    };
    let cfg = match cfg.unp {
        Some(u) => u,
        None => return Vec::new(),
    };
    if let Some(lang @ ("es" | "en")) = lang {
        let base = sentence.span().start().byte;
        return unpaired_in_text(std::slice::from_ref(sentence), sentence.text(), base, lang);
    }

    let tokens: Vec<_> = sentence.iter().collect();
    // byte gap between token i and i+1 is empty => glued
    let glued_left = |i: usize| -> bool {
        i > 0 && tokens[i].span().start().byte == tokens[i - 1].span().end().byte
    };
    let glued_right = |i: usize| -> bool {
        i + 1 < tokens.len() && tokens[i + 1].span().start().byte == tokens[i].span().end().byte
    };

    let mut out = Vec::new();
    // bracket stack: (token index, closer)
    let mut stack: Vec<(usize, char)> = Vec::new();
    // straight quote pairing: even occurrence closes, odd opens
    let mut quote_open: Option<usize> = None;

    for (i, token) in tokens.iter().enumerate() {
        let word = token.word().as_str();
        for (pos, c) in word.char_indices() {
            // a char is "glued" when attached to word content in the same
            // token, or to the neighbouring token without whitespace
            let at_start = pos == 0;
            let at_end = pos + c.len_utf8() >= word.len();
            let glue_open = !at_end || glued_right(i);
            let glue_close = !at_start || glued_left(i);
            let glue_either = glue_open || glue_close;
            let mut flag = |id: &'static str, msg: &'static str| {
                let start = token.span().start();
                let end = token.span().end();
                out.push(Suggestion::new(
                    id.to_string(),
                    msg.to_string(),
                    Span::new(start.byte..end.byte, start.char..end.char),
                    Vec::new(),
                ));
            };
            if cfg.brackets {
                match c {
                    '(' if glue_open || !cfg.glued_only => stack.push((i, ')')),
                    '[' if glue_open || !cfg.glued_only => stack.push((i, ']')),
                    '{' if glue_open || !cfg.glued_only => stack.push((i, '}')),
                    // LT's base GenericUnpairedBracketsRule pairs typographic
                    // quotes too (gl “Bo día” must flag the unmatched opener)
                    '\u{201c}' if glue_open || !cfg.glued_only => stack.push((i, '\u{201d}')),
                    '\u{2018}' if glue_open || !cfg.glued_only => stack.push((i, '\u{2019}')),
                    ')' | ']' | '}' | '\u{201d}' | '\u{2019}' if glue_close || !cfg.glued_only => {
                        // pop the matching opener; unmatched closer flags here
                        if let Some(p) = stack.iter().rposition(|(_, cl)| *cl == c) {
                            stack.remove(p);
                        } else {
                            flag(cfg.bracket_id, "Unpaired closing bracket.");
                        }
                    }
                    _ => {}
                }
            }
            if cfg.quotes && !cfg.lt_generic_quotes && c == '"' && (glue_either || !cfg.glued_only) {
                match quote_open.take() {
                    Some(_) => {}
                    None => quote_open = Some(i),
                }
            }
            if cfg.guillemets {
                match c {
                    '«' if glue_open || !cfg.glued_only => stack.push((i, '»')),
                    '»' if glue_close || !cfg.glued_only => {
                        if let Some(p) = stack.iter().rposition(|(_, cl)| *cl == c) {
                            stack.remove(p);
                        } else {
                            flag(cfg.bracket_id, "Unpaired closing guillemet.");
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // unmatched openers remain on the stack / in quote_open
    let mut bracket_offenders: Vec<usize> = stack.iter().map(|(i, _)| *i).collect();
    bracket_offenders.sort_unstable();
    bracket_offenders.dedup();
    for i in bracket_offenders {
        let start = tokens[i].span().start();
        let end = tokens[i].span().end();
        out.push(Suggestion::new(
            cfg.bracket_id.to_string(),
            "Unpaired opening bracket.".to_string(),
            Span::new(start.byte..end.byte, start.char..end.char),
            Vec::new(),
        ));
    }
    if cfg.lt_generic_quotes {
        // quotes handled by the GenericUnpairedQuotesRule replication;
        // brackets/guillemets stay on the char-level path above
        let inch = vec![has_inch(sentence.text()); tokens.len()];
        let mut quotes = generic_unpaired_quotes(&tokens, &inch, &cfg);
        quotes.extend(out);
        return quotes;
    }
    if let Some(i) = quote_open {
        let start = tokens[i].span().start();
        let end = tokens[i].span().end();
        out.push(Suggestion::new(
            cfg.quote_id.to_string(),
            "Unpaired opening quote.".to_string(),
            Span::new(start.byte..end.byte, start.char..end.char),
            Vec::new(),
        ));
    }
    out
}