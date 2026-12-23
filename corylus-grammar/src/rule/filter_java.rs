//! Runtime implementations of LanguageTool's Java `RuleFilter` classes.
//!
//! Each enum variant mirrors one Java filter family; the logic is ported
//! from LanguageTool 6.5 sources. Filters receive a [FilterCtx] with the
//! sentence, the fired match, its replacements and the language's
//! [FilterData] (speller, multitoken tables, confusion pairs).

use crate::rule::engine::composition::MatchSentence;
use crate::rule::filter_data::{
    levenshtein, osa_distance, remove_diacritics, FilterData, MultitokenSuggester,
};
use crate::rule::synthesizer::Synthesizer;
use crate::tokenizer::tag::Tagger;
use crate::types::{Position, Span, Token};
use crate::utils::regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Which language's weekday/month tables a date filter uses.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateLang {
    En,
    Es,
}

/// Variant of the `FindSuggestionsFilter` family.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindSuggVariant {
    En,
    Es,
}

/// A parsed LT `<filter class="...">` with its raw `args`
/// (values may contain `\N` backreferences resolved at runtime).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct JavaFilter {
    pub class: JClass,
    pub args: Vec<(String, String)>,
    /// Args whose values are Java regexes, translated at compile time.
    pub regex_args: Vec<(String, Regex)>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum JClass {
    /// `*DateCheckFilter` (+ the "WithSuggestions" behavior used by most languages).
    DateCheck {
        lang: DateLang,
        with_suggestions: bool,
    },
    YMDDateCheck {
        lang: DateLang,
    },
    FutureDate {
        lang: DateLang,
    },
    NewYearDate {
        lang: DateLang,
        ymd: bool,
    },
    DateRange,
    ShortenedYearRange,
    WhitespaceCheck,
    MultitokenSpeller,
    SuppressMisspelledSuggestions,
    FindSuggestions {
        variant: FindSuggVariant,
    },
    AdvancedSynthesizer,
    PartialPosTag,
    AddCommas,
    OrdinalSuffix,
    ConvertToSentenceCase,
    ConfusionCheck,
    NumberInWord,
    TextToNumber {
        lang: TextNumberLang,
    },
    PostponedAdjective {
        lang: PostponedAdjLang,
    },
    AdverbEn,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextNumberLang {
    Es,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostponedAdjLang {
    Es,
}

/// Everything a Java filter needs at runtime.
pub struct FilterCtx<'a, 't> {
    pub sentence: &'a MatchSentence<'t>,
    pub tagger: &'a Tagger,
    pub synth: Option<&'a Synthesizer>,
    pub data: &'a FilterData,
    /// Base (already expanded) message of the rule, without filter rewrites.
    pub message: String,
    pub span: Span,
    pub replacements: Vec<String>,
    /// Matched text (the original error string).
    pub matched_text: String,
    /// Indices (into the sentence) of the tokens matched by the pattern.
    pub matched_tokens: Vec<usize>,
    /// how many matched tokens there are up to the end of pattern element N (index N - 1)
    pub element_ends: Vec<usize>,
    /// Args of the currently applied filter (raw; `\N` unresolved).
    pub(crate) filter_args: Option<Vec<(String, String)>>,
    /// Regex args of the currently applied filter (already Java-translated).
    pub(crate) filter_regex_args: Option<Vec<(String, Regex)>>,
}

impl<'a, 't> FilterCtx<'a, 't> {
    /// The index of the first matched token in the sentence (LT's `patternTokenPos`).
    pub fn pattern_token_pos(&self) -> usize {
        self.matched_tokens.first().copied().unwrap_or(0)
    }

    pub fn arg(&self, key: &str) -> Option<String> {
        self.args_get(key).map(|v| self.resolve_arg(&v))
    }

    pub fn args_get(&self, key: &str) -> Option<String> {
        self.filter_args
            .as_ref()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    pub fn args_contains(&self, key: &str) -> bool {
        self.args_get(key).is_some()
    }

    /// A pre-compiled regex arg (cloned).
    pub fn regex_arg(&self, key: &str) -> Option<Regex> {
        self.filter_regex_args
            .as_ref()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    /// Replaces `\N` backreferences with the text of the N-th matched token.
    fn resolve_arg(&self, value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        let chars: Vec<char> = value.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                let mut j = i + 1;
                let mut num = 0usize;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    num = num * 10 + (chars[j] as usize - '0' as usize);
                    j += 1;
                }
                // `\N` names the pattern element, so an absent optional one takes no place
                let token = num
                    .checked_sub(1)
                    .and_then(|n| self.element_ends.get(n))
                    .and_then(|&end| end.checked_sub(1));
                if let Some(token) = token {
                    if let Some(&idx) = self.matched_tokens.get(token) {
                        out.push_str(self.sentence.index(idx).word().as_str());
                    }
                }
                i = j;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }

    /// Text of the n-th matched token.
    fn token_at_matched(&self, n: usize) -> Option<&str> {
        let &idx = self.matched_tokens.get(n)?;
        Some(self.sentence.index(idx).word().as_str())
    }

    /// Span of the n-th matched token.
    fn token_span_at_matched(&self, n: usize) -> Option<Span> {
        let &idx = self.matched_tokens.get(n)?;
        Some(self.sentence.index(idx).span().clone())
    }

    fn token_has_space_before_at_matched(&self, n: usize) -> bool {
        self.matched_tokens
            .get(n)
            .map(|&idx| self.sentence.index(idx).has_space_before())
            .unwrap_or(false)
    }

    /// Span covering matched tokens n..=m.
    fn matched_range_span(&self, n: usize, m: usize) -> Option<Span> {
        let start = self.token_span_at_matched(n)?;
        let end = self.token_span_at_matched(m)?;
        Some(Span::from_positions(start.start(), end.end()))
    }

    /// LT's `RuleFilter.getPosition`: `marker`/`marker+N` or a plain 1-based
    /// index, over the matched tokens. Returns the 1-based index.
    fn get_position(&self, spec: &str) -> Option<usize> {
        if spec.starts_with("marker") {
            let mut i = 0;
            while i < self.matched_tokens.len() {
                let token = self.sentence.index(self.matched_tokens[i]);
                // index 0 is the sentence start, which is never the marker
                if self.matched_tokens[i] > 0
                    && token.span().char().start >= self.span.char().start
                {
                    break;
                }
                i += 1;
            }
            i += 1;
            if spec.len() > "marker".len() {
                let off: usize = spec.trim_start_matches("marker").parse().ok()?;
                i += off;
            }
            Some(i)
        } else {
            spec.parse().ok()
        }
    }

    fn sentence_tokens(&self) -> Vec<&Token<'_>> {
        (0..self.sentence.len()).map(|i| self.sentence.index(i)).collect()
    }

    /// The tokens matched by the pattern (LT passes `Arrays.copyOfRange(
    /// tokens, firstMatchToken, lastMatchToken + 1)` to its filters).
    fn matched_token_refs(&self) -> Vec<&Token<'_>> {
        self.matched_tokens
            .iter()
            .map(|&i| self.sentence.index(i))
            .collect()
    }
}

/// Result of a Java filter: possibly a new span, replacements and message.
pub struct JavaOutcome {
    pub span: Span,
    pub replacements: Vec<String>,
    pub message: Option<String>,
}

fn keep(ctx: &FilterCtx, replacements: Vec<String>) -> Option<JavaOutcome> {
    Some(JavaOutcome {
        span: ctx.span.clone(),
        replacements,
        message: None,
    })
}

impl JavaFilter {
    pub(crate) fn apply(&self, ctx: &mut FilterCtx) -> Option<JavaOutcome> {
        ctx.filter_args = Some(self.args.clone());
        ctx.filter_regex_args = Some(self.regex_args.clone());
        let out = self.class.apply(ctx);
        ctx.filter_args = None;
        ctx.filter_regex_args = None;
        out
    }
}

impl JClass {
    fn apply(&self, ctx: &mut FilterCtx) -> Option<JavaOutcome> {
        // filters that build on the rule suggestions read them from `ctx` too
        let replacements = ctx.replacements.clone();
        match self {
            JClass::DateCheck {
                lang,
                with_suggestions,
            } => date::date_check(ctx, *lang, *with_suggestions, date::DateInput::Separate),
            JClass::YMDDateCheck { lang } => {
                date::date_check(ctx, *lang, true, date::DateInput::Ymd)
            }
            JClass::FutureDate { lang } => date::future_date(ctx, *lang, replacements),
            JClass::NewYearDate { lang, ymd } => date::new_year_date(ctx, *lang, *ymd, replacements),
            JClass::DateRange => {
                let x: i64 = ctx.arg("x")?.parse().ok()?;
                let y: i64 = ctx.arg("y")?.parse().ok()?;
                if x >= y {
                    keep(ctx, replacements)
                } else {
                    None
                }
            }
            JClass::ShortenedYearRange => {
                let xs = ctx.arg("x")?;
                let ys = ctx.arg("y")?;
                let x: i64 = xs.parse().ok()?;
                let prefix: String = xs.chars().take(2).collect();
                let y: i64 = format!("{}{}", prefix, ys).parse().ok()?;
                if x >= y {
                    keep(ctx, replacements)
                } else {
                    None
                }
            }
            JClass::WhitespaceCheck => {
                let ws_char = ctx.arg("whitespaceChar")?;
                let pos: usize = ctx.arg("position")?.parse().ok()?;
                let tokens = ctx.matched_token_refs();
                let token = tokens.get(pos.checked_sub(1)?)?;
                let has_ws = if token.has_space_before() { " " } else { "" };
                if has_ws != ws_char {
                    keep(ctx, replacements)
                } else {
                    None
                }
            }
            JClass::MultitokenSpeller => multitoken::apply(ctx),
            JClass::SuppressMisspelledSuggestions => suppress_misspelled(ctx, replacements),
            JClass::FindSuggestions { variant } => find_suggestions(ctx, *variant),
            JClass::AdvancedSynthesizer => advanced_synthesizer(ctx, replacements),
            JClass::PartialPosTag => partial_pos_tag(ctx, replacements),
            JClass::AddCommas => add_commas(ctx),
            JClass::OrdinalSuffix => {
                let mut ordinal: String = replacements
                    .first()
                    .map(|x| x.chars().filter(|c| c.is_ascii_digit()).collect())
                    .unwrap_or_default();
                if ordinal.is_empty() {
                    return None;
                }
                if ordinal.ends_with("11") || ordinal.ends_with("12") || ordinal.ends_with("13") {
                    ordinal.push_str("th");
                } else if ordinal.ends_with('1') {
                    ordinal.push_str("st");
                } else if ordinal.ends_with('2') {
                    ordinal.push_str("nd");
                } else if ordinal.ends_with('3') {
                    ordinal.push_str("rd");
                } else {
                    ordinal.push_str("th");
                }
                keep(ctx, vec![ordinal])
            }
            JClass::ConvertToSentenceCase => convert_to_sentence_case(ctx),
            JClass::ConfusionCheck => confusion_check(ctx, replacements, false),
            JClass::NumberInWord => number_in_word(ctx, replacements),
            JClass::TextToNumber { lang } => text_to_number(ctx, *lang, replacements),
            JClass::PostponedAdjective { lang } => {
                postponed_adjective(ctx, *lang, replacements)
            }
            JClass::AdverbEn => adverb_filter_en(ctx, replacements),
        }
    }
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// Current (year, month 1-12, day), honoring `CORYLUS_GRAMMAR_DATE_ANCHOR=YYYY-MM-DD`
/// so tests can reproduce LT's JUnit-test date hack (2014-01-01).
pub fn now() -> (i32, u32, u32) {
    static ANCHOR: OnceLock<Option<(i32, u32, u32)>> = OnceLock::new();
    let anchor = ANCHOR.get_or_init(|| {
        std::env::var("CORYLUS_GRAMMAR_DATE_ANCHOR")
            .ok()
            .and_then(|v| parse_ymd(&v))
    });
    if let Some(date) = anchor {
        return *date;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|x| x.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    civil_from_days(days)
}

/// Whether the test date anchor is active (LT's `TestHackHelper.isJUnitTest`).
fn test_hack() -> bool {
    std::env::var("CORYLUS_GRAMMAR_DATE_ANCHOR").is_ok()
}

fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.splitn(3, '-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    Some((y, m, d))
}

/// Howard Hinnant's `civil_from_days`.
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

/// Days since the Unix epoch (1970-01-01).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

fn valid_date(y: i32, m: u32, d: u32) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

/// Java `Calendar.DAY_OF_WEEK`: Sunday=1 ... Saturday=7.
fn day_of_week(y: i32, m: u32, d: u32) -> u32 {
    let days = days_from_civil(y, m, d);
    // 1970-01-01 was a Thursday (5)
    ((days + 4).rem_euclid(7) + 1) as u32
}

pub(crate) fn uppercase_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn is_capitalized(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => {
            c.is_uppercase()
                && !chars.as_str().is_empty()
                && chars.all(|x| !x.is_alphabetic() || x.is_lowercase())
        }
        None => false,
    }
}

pub(crate) fn is_all_uppercase(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic()) && s.chars().all(|c| !c.is_lowercase())
}

/// `StringTools.preserveCase`.
pub(crate) fn preserve_case(input: &str, sample: &str) -> String {
    if is_all_uppercase(sample) {
        input.to_uppercase()
    } else if sample.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
        uppercase_first(input)
    } else {
        input.to_string()
    }
}

/// `StringTools.trimSpecialCharacters`: trim non-alphanumeric chars from both ends.
fn trim_special(s: &str) -> String {
    s.trim_matches(|c: char| !c.is_alphanumeric()).to_string()
}

fn is_known_word_ctx(ctx: &FilterCtx, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    if let Some(speller) = ctx.data.speller.as_ref() {
        if !speller.is_empty() {
            let mut any = false;
            for token in word.split(|c: char| c.is_whitespace() || c == '-') {
                if token.is_empty() {
                    continue;
                }
                any = true;
                if !speller.is_known(token) {
                    return false;
                }
            }
            if any {
                return true;
            }
        }
    }
    // fall back to the analyzer dictionary
    is_tagged(word, ctx.tagger)
}

pub(crate) fn is_tagged(replacement: &str, tagger: &Tagger) -> bool {
    let parts: Vec<&str> = replacement
        .split(|c: char| {
            c.is_whitespace() || crate::utils::splitting_chars().chars().any(|s| s == c)
        })
        .filter(|p| p.chars().any(char::is_alphabetic))
        .collect();

    if parts.is_empty() {
        return true;
    }

    parts.iter().all(|part| {
        tagger.id_word((*part).into()).1.is_some()
            || tagger.id_word(part.to_lowercase().into()).1.is_some()
            || tagger.id_word(part.to_uppercase().into()).1.is_some()
    })
}

/// Java `String.matches`/`matchesPosTagRegex`: full-string regex match.
fn matches_full_regex(regex: &Regex, text: &str) -> bool {
    regex
        .captures(text)
        .and_then(|c| c.get(0))
        .map(|m| m.as_str() == text)
        .unwrap_or(false)
}

fn matches_full(regex: &Regex, text: &str) -> bool {
    regex
        .captures(text)
        .and_then(|c| c.get(0))
        .map(|m| m.as_str() == text)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// date filter family
// ---------------------------------------------------------------------------

mod date {
    use super::*;

    pub enum DateInput {
        Separate,
        Ymd,
    }

    fn weekday_from_string(lang: DateLang, s: &str) -> Option<u32> {
        let day = trim_special(&s.to_lowercase().replace('\u{00AD}', ""));
        let day = day.as_str();
        let starts = |p: &str| day.starts_with(p);
        let eq = |p: &str| day == p;
        Some(match lang {

            DateLang::En if starts("su") => 1,
            DateLang::En if starts("mo") => 2,
            DateLang::En if starts("tu") => 3,
            DateLang::En if starts("we") => 4,
            DateLang::En if starts("th") => 5,
            DateLang::En if starts("fr") => 6,
            DateLang::En if starts("sa") => 7,

            DateLang::Es if eq("do") || eq("domingo") => 1,
            DateLang::Es if eq("lu") || eq("lunes") => 2,
            DateLang::Es if eq("ma") || eq("martes") => 3,
            DateLang::Es if eq("mi") || eq("miércoles") => 4,
            DateLang::Es if eq("ju") || eq("jueves") => 5,
            DateLang::Es if eq("vi") || eq("viernes") => 6,
            DateLang::Es if eq("sa") || eq("sábado") => 7,

            _ => return None,
        })
    }

    fn month_from_string(lang: DateLang, s: &str) -> Option<u32> {
        let mon = trim_special(&s.to_lowercase().replace('\u{00AD}', ""));
        let mon = mon.as_str();
        let starts = |p: &str| mon.starts_with(p);
        let eq = |p: &str| mon == p;
        Some(match lang {

            DateLang::En if starts("jan") => 1,
            DateLang::En if starts("feb") => 2,
            DateLang::En if starts("mar") => 3,
            DateLang::En if starts("apr") => 4,
            DateLang::En if starts("may") => 5,
            DateLang::En if starts("jun") => 6,
            DateLang::En if starts("jul") => 7,
            DateLang::En if starts("aug") => 8,
            DateLang::En if starts("sep") => 9,
            DateLang::En if starts("oct") => 10,
            DateLang::En if starts("nov") => 11,
            DateLang::En if starts("dec") => 12,

            DateLang::Es if starts("en") => 1,
            DateLang::Es if starts("fe") => 2,
            DateLang::Es if starts("mar") || starts("mzo") => 3,
            DateLang::Es if starts("ab") => 4,
            DateLang::Es if starts("may") || starts("my") => 5,
            DateLang::Es if starts("jun") || eq("jn") => 6,
            DateLang::Es if starts("jul") || eq("jl") => 7,
            DateLang::Es if starts("ag") => 8,
            DateLang::Es if starts("se") || starts("sep") => 9,
            DateLang::Es if starts("oc") => 10,
            DateLang::Es if starts("no") => 11,
            DateLang::Es if starts("di") => 12,

            _ => return None,
        })
    }

    /// Localized display name of a weekday (1=Sunday..7=Saturday).
    fn weekday_display(lang: DateLang, dow: u32) -> &'static str {
        const EN: [&str; 7] = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        const ES: [&str; 7] = [
            "domingo",
            "lunes",
            "martes",
            "miércoles",
            "jueves",
            "viernes",
            "sábado",
        ];
        let idx = dow.saturating_sub(1) as usize;
        match lang {
            DateLang::En => EN[idx],
            DateLang::Es => ES[idx],
        }
    }

    /// Parses the day of the month: digits with optional suffix.
    fn day_of_month(s: &str) -> Option<u32> {
        let s = s.replace('\u{00AD}', "");
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits.parse().ok();
        }
        Some(0)
    }

    fn error_message_wrong_year(lang: DateLang) -> &'static str {
        match lang {
            DateLang::En => "This date is wrong. Did you mean \"{currentYear}\"?",
            DateLang::Es => "Este fecha no es correcta. ¿Se refería al año \"{currentYear}\"?",
        }
    }

    fn day_str_like_original_en(day: &str, original: &str) -> String {
        if original.chars().all(|c| c.is_ascii_digit()) {
            return day.to_string();
        }
        let n: i32 = day.parse().unwrap_or(0);
        if (11..=13).contains(&n) {
            return format!("{}th", n);
        }
        match n % 10 {
            1 => format!("{}st", n),
            2 => format!("{}nd", n),
            3 => format!("{}rd", n),
            _ => format!("{}th", n),
        }
    }

    fn parse_month(lang: DateLang, s: &str) -> Option<u32> {
        if s.chars().all(|c| c.is_ascii_digit()) && !s.is_empty() {
            s.parse().ok()
        } else {
            month_from_string(lang, s)
        }
    }

    pub fn future_date(
        ctx: &mut FilterCtx,
        lang: DateLang,
        replacements: Vec<String>,
    ) -> Option<JavaOutcome> {
        let year_str = ctx.arg("year")?;
        if std::env::var("CORYLUS_GRAMMAR_DEBUG_FILTER").is_ok() {
            eprintln!(
                "FutureDateFilter: year={:?} month={:?} day={:?} matched_tokens={:?} span={:?}",
                year_str,
                ctx.arg("month"),
                ctx.arg("day"),
                ctx.matched_tokens,
                ctx.span
            );
        }
        let month_str = ctx.arg("month")?;
        let day_str = ctx.arg("day")?;

        let year: i32 = year_str.parse().ok()?;
        let month = parse_month(lang, &month_str)?;
        let day = day_of_month(&day_str)?;

        if !valid_date(year, month, day) {
            return None;
        }
        let (ny, nm, nd) = now();
        let date_days = days_from_civil(year, month, day);
        let now_days = days_from_civil(ny, nm, nd);
        if date_days > now_days {
            keep(ctx, replacements)
        } else {
            None
        }
    }

    pub fn new_year_date(
        ctx: &mut FilterCtx,
        lang: DateLang,
        ymd: bool,
        replacements: Vec<String>,
    ) -> Option<JavaOutcome> {
        let (year_str, month_str, day_str) = if ymd {
            let date = ctx.arg("date")?;
            let mut parts = date.split('-');
            let y = parts.next()?.to_string();
            let m = parts.next()?.to_string();
            let d = parts.next()?.to_string();
            (Some(y), m, d)
        } else {
            (ctx.arg("year"), ctx.arg("month")?, ctx.arg("day")?)
        };

        let year: i32 = year_str.as_ref()?.parse().ok()?;
        let month = parse_month(lang, &month_str)?;
        let day = day_of_month(&day_str)?;

        if !valid_date(year, month, day) {
            return None;
        }

        let (cur_year, cur_month, _) = now();
        if cur_month == 1 && month != 12 && year + 1 == cur_year {
            let mut message = ctx
                .message
                .replace("{year}", &year.to_string())
                .replace("{realYear}", &cur_year.to_string());
            if ymd {
                let real_date = format!("{}-{}-{}", year + 1, month_str, day_str);
                message = message.replace("{realDate}", &real_date);
            }
            Some(JavaOutcome {
                span: ctx.span.clone(),
                replacements,
                message: Some(message),
            })
        } else {
            None
        }
    }

    pub fn date_check(
        ctx: &mut FilterCtx,
        lang: DateLang,
        with_suggestions: bool,
        input: DateInput,
    ) -> Option<JavaOutcome> {
        if !with_suggestions {
            date_check_plain(ctx, lang, input)
        } else {
            date_check_with_suggestions(ctx, lang)
        }
    }

    fn date_check_plain(
        ctx: &mut FilterCtx,
        lang: DateLang,
        input: DateInput,
    ) -> Option<JavaOutcome> {
        let (day_str, month_str, year_str) = match input {
            DateInput::Separate => (
                ctx.arg("day")?,
                ctx.arg("month")?,
                ctx.arg("year"),
            ),
            DateInput::Ymd => {
                let date = ctx.arg("date")?;
                let mut iter = date.split('-');
                let a = iter.next()?.to_string();
                let b = iter.next()?.to_string();
                let c = iter.next()?.to_string();
                (c, b, Some(a))
            }
        };

        let weekday_str = ctx.arg("weekDay")?;
        let dow_str = weekday_from_string(lang, &weekday_str)?;
        let month = parse_month(lang, &month_str)?;
        let day = day_of_month(&day_str)?;
        let year: i32 = match year_str {
            Some(y) => y.parse().ok()?,
            None => {
                if test_hack() {
                    2014
                } else {
                    now().0
                }
            }
        };

        if !valid_date(year, month, day) {
            return None;
        }

        let dow_date = day_of_week(year, month, day);
        if dow_str != dow_date {
            let current_year = if test_hack() { 2014 } else { now().0 };
            let message = ctx
                .message
                .replace("{realDay}", weekday_display(lang, dow_date))
                .replace("{day}", weekday_display(lang, dow_str))
                .replace("{currentYear}", &current_year.to_string());
            Some(JavaOutcome {
                span: ctx.span.clone(),
                replacements: std::mem::take(&mut ctx.replacements),
                message: Some(message),
            })
        } else {
            None
        }
    }

    fn date_check_with_suggestions(
        ctx: &mut FilterCtx,
        lang: DateLang,
    ) -> Option<JavaOutcome> {
        // the args count pattern elements from 1, and an optional one ("lunes 23"
        // without the comma) takes no matched token
        let ends = ctx.element_ends.clone();
        let index = |value: String| {
            let element = value.parse::<usize>().ok()?.checked_sub(1)?;
            ends.get(element)?.checked_sub(1)
        };
        let weekday_pos = index(ctx.arg("weekDay")?)?;
        let date_pos = ctx.arg("date").and_then(index);

        let (day_pos, month_pos, year_pos, day_str, month_str, year_str, full_date) =
            if let Some(dp) = date_pos {
                let token = ctx.token_at_matched(dp)?;
                let parts: Vec<&str> = token.split('-').collect();
                if parts.len() != 3 {
                    return None;
                }
                (
                    dp,
                    dp,
                    Some(dp),
                    parts[2].to_string(),
                    parts[1].to_string(),
                    Some(parts[0].to_string()),
                    true,
                )
            } else {
                let day_pos = index(ctx.arg("day")?)?;
                let month_pos = index(ctx.arg("month")?)?;
                let year_pos = ctx.arg("year").and_then(index);
                let day_str = ctx.token_at_matched(day_pos)?.to_string();
                let month_str = ctx.token_at_matched(month_pos)?.to_string();
                let year_str = match year_pos {
                    Some(yp) => Some(ctx.token_at_matched(yp)?.to_string()),
                    None => None,
                };
                (day_pos, month_pos, year_pos, day_str, month_str, year_str, false)
            };

        let weekday_str = ctx.token_at_matched(weekday_pos)?.to_string();
        let dow_str = weekday_from_string(lang, &weekday_str.replace('\u{00AD}', ""))?;

        let month = parse_month(lang, &month_str)?;
        let day = day_of_month(&day_str.replace('\u{00AD}', ""))?;
        let year: i32 = match &year_str {
            Some(y) => y.parse().ok()?,
            None => {
                if test_hack() {
                    2014
                } else {
                    now().0
                }
            }
        };

        if !valid_date(year, month, day) {
            return None;
        }

        let dow_date = day_of_week(year, month, day);
        if dow_str == dow_date {
            return None;
        }

        let current_year = if test_hack() { 2014 } else { now().0 };

        // suggest changing the year (to the current year)
        if valid_date(current_year, month, day)
            && dow_str == day_of_week(current_year, month, day)
        {
            let message = error_message_wrong_year(lang)
                .replace("{currentYear}", &current_year.to_string());
            let span = ctx.token_span_at_matched(year_pos.unwrap_or(day_pos))?;
            let replacement = if full_date {
                format!("{}-{}-{}", current_year, month_str, day_str)
            } else {
                current_year.to_string()
            };
            return Some(JavaOutcome {
                span,
                replacements: vec![replacement],
                message: Some(message),
            });
        }

        // suggest changing day of week or day of month
        let message = ctx
            .message
            .clone()
            .replace("{realDay}", weekday_display(lang, dow_date))
            .replace("{day}", weekday_display(lang, dow_str))
            .replace("{currentYear}", &current_year.to_string());

        let (start_idx, end_idx) = if weekday_pos < day_pos {
            (weekday_pos, day_pos)
        } else {
            (day_pos, weekday_pos)
        };
        let span = ctx.matched_range_span(start_idx, end_idx)?;

        let mut suggestions = Vec::new();

        // suggest changing day of week
        let mut suggestion = String::new();
        for j in start_idx..=end_idx {
            if let Some(text) = ctx.token_at_matched(j) {
                if j > start_idx && ctx.token_has_space_before_at_matched(j) {
                    suggestion.push(' ');
                }
                if j == weekday_pos {
                    suggestion.push_str(&preserve_case(weekday_display(lang, dow_date), text));
                } else {
                    suggestion.push_str(text);
                }
            }
        }
        if !suggestion.is_empty() {
            suggestions.push(suggestion);
        }

        // suggest changing day of month
        let mut corrected_day = String::new();
        let mut diff = 1u32;
        while diff < 7 {
            if day > diff
                && valid_date(year, month, day - diff)
                && dow_str == day_of_week(year, month, day - diff)
            {
                corrected_day = (day - diff).to_string();
                break;
            }
            if day + diff < 32
                && valid_date(year, month, day + diff)
                && dow_str == day_of_week(year, month, day + diff)
            {
                corrected_day = (day + diff).to_string();
                break;
            }
            diff += 1;
        }
        if !corrected_day.is_empty() {
            let mut suggestion = String::new();
            for j in start_idx..=end_idx {
                if let Some(text) = ctx.token_at_matched(j) {
                    if j > start_idx && ctx.token_has_space_before_at_matched(j) {
                        suggestion.push(' ');
                    }
                    if j == day_pos {
                        if full_date {
                            suggestion.push_str(&format!(
                                "{}-{}-{}",
                                year_str.clone().unwrap_or_default(),
                                month_str,
                                corrected_day
                            ));
                        } else if lang == DateLang::En {
                            suggestion
                                .push_str(&day_str_like_original_en(&corrected_day, &day_str));
                        } else {
                            suggestion.push_str(&corrected_day);
                        }
                    } else {
                        suggestion.push_str(text);
                    }
                }
            }
            if !suggestion.is_empty() {
                suggestions.push(suggestion);
            }
        }

        Some(JavaOutcome {
            span,
            replacements: suggestions,
            message: Some(message),
        })
    }
}

// ---------------------------------------------------------------------------
// multitoken speller
// ---------------------------------------------------------------------------

mod multitoken {
    use super::*;

    const MAX_LENGTH_DIFF: usize = 3;

    pub fn apply(ctx: &mut FilterCtx) -> Option<JavaOutcome> {
        let suggester = ctx.data.multitoken.as_ref()?;
        if suggester.is_empty() {
            return None;
        }

        let underlined_error = ctx.matched_text.clone();
        // LT gives up on these before the search
        let letters = underlined_error.chars().filter(|c| c.is_alphabetic()).count();
        if underlined_error.chars().count() > 50 || letters < 2 {
            return None;
        }
        if std::env::var("CORYLUS_GRAMMAR_DEBUG_FILTER").is_ok() {
            eprintln!("MultitokenSpellerFilter: error={:?} data={}", underlined_error, ctx.data.multitoken.is_some());
        }

        let all_accepted = ctx.data.multitoken_speller_check
            && !underlined_error
                .split_whitespace()
                .any(|w| !is_known_word_ctx(ctx, w));

        let replacements = get_suggestions(suggester, ctx, &underlined_error, all_accepted);
        if std::env::var("CORYLUS_GRAMMAR_DEBUG_FILTER").is_ok() {
            eprintln!("MultitokenSpellerFilter: suggestions={:?}", replacements);
        }
        if replacements.is_empty() {
            return None;
        }

        let replacements = if underlined_error.chars().count() > 4
            && is_all_uppercase(&underlined_error)
        {
            let mut out = Vec::new();
            for r in &replacements {
                let new = r.to_uppercase();
                if !out.contains(&new) && new != underlined_error {
                    out.push(new);
                }
            }
            out
        } else {
            let tokens = ctx.sentence_tokens();
            // LT's index 0 is the SENT_START pseudo-token; ours starts at 0
            let mut words_start = 0;
            while words_start < tokens.len()
                && (is_punct(tokens[words_start].word().as_str())
                    || !tokens[words_start]
                        .word()
                        .as_str()
                        .chars()
                        .any(char::is_alphabetic))
            {
                words_start += 1;
            }
            if ctx.pattern_token_pos() == words_start {
                let mut out = Vec::new();
                for r in &replacements {
                    let new = if r.chars().all(|c| !c.is_uppercase()) {
                        uppercase_first(r)
                    } else {
                        r.clone()
                    };
                    if !out.contains(&new) && new != underlined_error {
                        out.push(new);
                    }
                }
                out
            } else {
                let mut out = Vec::new();
                for r in &replacements {
                    if !out.contains(r) && r != &underlined_error {
                        out.push(r.clone());
                    }
                }
                out
            }
        };

        if replacements.is_empty() {
            return None;
        }

        keep(ctx, replacements)
    }

    fn is_punct(s: &str) -> bool {
        s.chars().count() == 1
            && s.chars()
                .next()
                .map(|c| c.is_ascii_punctuation() || c.is_whitespace())
                .unwrap_or(false)
    }

    /// Faithful port of `MultitokenSpeller.getSuggestions`.
    fn get_suggestions(
        suggester: &MultitokenSuggester,
        ctx: &FilterCtx,
        original_word: &str,
        are_tokens_accepted: bool,
    ) -> Vec<String> {
        let word = original_word.replace("- ", "-").replace(" -", "-");
        if discard_run_on_words(ctx, &word) {
            return Vec::new();
        }
        let normalized = MultitokenSuggester::normalize_key(&word);
        let mut weighted: Vec<(usize, String)> = Vec::new();

        let no_spaces_key = normalized.replace(' ', "");
        if let Some(candidates) = suggester.no_spaces.get(&no_spaces_key) {
            if stop_searching(candidates, original_word) {
                return Vec::new();
            }
            for candidate in candidates {
                weighted.push((0, candidate.clone()));
            }
        }

        if weighted.is_empty() {
            let first_char = normalized.chars().next().unwrap_or(' ');
            if let Some(bucket) = suggester.by_char.get(&first_char) {
                for (normalized_candidate, candidates) in bucket {
                    let length = normalized_candidate.chars().count();
                    if length.abs_diff(word.chars().count()) > MAX_LENGTH_DIFF {
                        continue;
                    }
                    if stop_searching(candidates, original_word) {
                        return Vec::new();
                    }
                    let candidate_parts: Vec<&str> =
                        normalized_candidate.split(' ').collect();
                    let word_parts: Vec<&str> = normalized.split(' ').collect();
                    let distances = distances_per_word(&candidate_parts, &word_parts);
                    let total: usize = distances.iter().sum();
                    if total < 1 {
                        for c in candidates {
                            weighted.push((0, c.clone()));
                        }
                        if weighted.len() == 2 {
                            break;
                        }
                        continue;
                    }
                    if normalized_candidate.chars().count() < 7 {
                        continue;
                    }
                    let mut exceeds = false;
                    for (i, &d) in distances.iter().enumerate() {
                        let max_d = if word_parts
                            .get(i)
                            .map(|w| w.chars().count() > 5)
                            .unwrap_or(false)
                            && candidate_parts
                                .get(i)
                                .map(|c| c.chars().count() > 4)
                                .unwrap_or(false)
                        {
                            2
                        } else {
                            1
                        };
                        if d > max_d {
                            exceeds = true;
                            break;
                        }
                    }
                    if exceeds {
                        continue;
                    }
                    if total <= max_edit_distance(normalized_candidate, &normalized) {
                        for c in candidates {
                            weighted.push((total, c.clone()));
                        }
                    }
                }
            }
        }

        if weighted.is_empty() {
            return Vec::new();
        }
        weighted.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let weight_first = weighted[0].0;
        if are_tokens_accepted && weighted[0].1.to_uppercase() == original_word {
            return Vec::new();
        }
        if are_tokens_accepted && weight_first > 1 {
            return Vec::new();
        }
        let mut results = Vec::new();
        for (weight, word) in weighted {
            if weight - weight_first < 1 && !results.contains(&word) {
                results.push(word);
            }
        }
        results
    }

    fn stop_searching(candidates: &[String], original: &str) -> bool {
        for c in candidates {
            if c == original {
                return true;
            }
        }
        for c in candidates {
            if *c == c.to_lowercase() && title_case(c) == *original {
                return true;
            }
        }
        false
    }

    /// The first letter after each space or hyphen in uppercase.
    fn title_case(text: &str) -> String {
        let mut next = true;
        text.chars()
            .flat_map(|c| {
                let upper = std::mem::replace(&mut next, c == ' ' || c == '-') && !next;
                if upper { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
            })
            .collect()
    }

    fn is_anagram(a: &str, b: &str) -> bool {
        if a.chars().count() != b.chars().count() {
            return false;
        }
        let mut av: Vec<char> = a.chars().collect();
        let mut bv: Vec<char> = b.chars().collect();
        av.sort();
        bv.sort();
        av == bv
    }

    fn levenshtein_lang(s1: &str, s2: &str) -> usize {
        if s1.replace(' ', "") == s2.replace(' ', "") {
            return 0;
        }
        let mut distance = levenshtein(s1, s2);
        let ns1 = s1.replace('y', "i").replace("ko", "co").replace("ka", "ca");
        let ns2 = s2.replace('y', "i").replace("ko", "co").replace("ka", "ca");
        if s1 != ns1 || s2 != ns2 {
            distance = distance.min(levenshtein(&ns1, &ns2));
        }
        let anagram = is_anagram(s1, s2);
        if distance > 1 && anagram {
            distance -= 1;
        }
        if distance > 0 && s1.chars().count() == s2.chars().count() && anagram {
            distance = 1;
        }
        distance
    }

    fn distances_per_word(parts1: &[&str], parts2: &[&str]) -> Vec<usize> {
        if parts1.len() == parts2.len() && parts1.len() > 1 {
            parts1
                .iter()
                .zip(parts2.iter())
                .map(|(a, b)| levenshtein_lang(a, b))
                .collect()
        } else {
            let s1 = parts1.join(" ");
            let s2 = parts2.join(" ");
            vec![levenshtein_lang(&s1, &s2)]
        }
    }

    fn char_distance(a: char, b: char) -> f32 {
        if a == b {
            return 0.0;
        }
        if (a == 's' && b == 'z') || (a == 'z' && b == 's') {
            return 0.2;
        }
        if (a == 'b' && b == 'v') || (a == 'v' && b == 'b') {
            return 0.2;
        }
        if (a == 'i' && b == 'y') || (a == 'y' && b == 'i') {
            return 0.0;
        }
        1.0
    }

    fn max_edit_distance(candidate: &str, word: &str) -> usize {
        let total_length = word.chars().count();
        let correct_length = total_length.saturating_sub(number_of_correct_chars(candidate, word));
        let parts1: Vec<&str> = candidate.split(' ').collect();
        let parts2: Vec<&str> = word.split(' ').collect();
        let first_char_wrong = if parts1.len() == parts2.len() && parts1.len() == 2 {
            char_distance(
                parts1[0].chars().next().unwrap_or(' '),
                parts2[0].chars().next().unwrap_or(' '),
            ) + char_distance(
                parts1[1].chars().next().unwrap_or(' '),
                parts2[1].chars().next().unwrap_or(' '),
            )
        } else {
            0.0
        };
        if correct_length <= 7 {
            (2.0 - first_char_wrong) as usize
        } else {
            (2.0 + 0.25 * (correct_length - 7) as f32 - 0.6 * first_char_wrong) as usize
        }
    }

    fn number_of_correct_chars(s1: &str, s2: &str) -> usize {
        let parts1: Vec<&str> = s1.split(' ').collect();
        let parts2: Vec<&str> = s2.split(' ').collect();
        let mut correct = 0;
        if parts1.len() == parts2.len() && parts1.len() > 1 {
            for (a, b) in parts1.iter().zip(parts2.iter()) {
                if a == b {
                    correct += a.chars().count();
                }
            }
        }
        correct
    }

    fn discard_run_on_words(ctx: &FilterCtx, underlined_error: &str) -> bool {
        let parts: Vec<&str> = underlined_error.split(' ').collect();
        if parts.len() == 2 {
            if is_capitalized(parts[1]) {
                return false;
            }
            if parts[0].is_empty() || parts[1].is_empty() {
                return true;
            }
            let p0_chars: Vec<char> = parts[0].chars().collect();
            let p1_chars: Vec<char> = parts[1].chars().collect();
            if p0_chars.is_empty() || p1_chars.is_empty() {
                return true;
            }
            let sugg1a: String = p0_chars[..p0_chars.len() - 1].iter().collect();
            let sugg1b: String = format!(
                "{}{}",
                p0_chars[p0_chars.len() - 1],
                parts[1]
            );
            if is_known_word_ctx(ctx, &sugg1a) && is_known_word_ctx(ctx, &sugg1b) {
                return true;
            }
            let sugg2a: String = format!("{}{}", parts[0], p1_chars[0]);
            let sugg2b: String = p1_chars[1..].iter().collect();
            return is_known_word_ctx(ctx, &sugg2a) && is_known_word_ctx(ctx, &sugg2b);
        }
        false
    }
}

// ---------------------------------------------------------------------------
// suppress misspelled suggestions
// ---------------------------------------------------------------------------

fn suppress_misspelled(ctx: &mut FilterCtx, replacements: Vec<String>) -> Option<JavaOutcome> {
    let suppress_match = ctx
        .arg("suppressMatch")
        .map(|x| !x.eq_ignore_ascii_case("false"))
        .unwrap_or(true);
    let suppress_postag = ctx.arg("SuppressPostag");

    let mut new_replacements = Vec::new();
    for replacement in &replacements {
        if !is_misspelled_word(ctx, replacement) {
            match &suppress_postag {
                Some(regex) => {
                    let re = Regex::new(regex.clone());
                    let matches = ctx
                        .tagger
                        .get_tags_with_options(replacement, Some(false), Some(false))
                        .any(|data| matches_full(&re, data.pos().as_str()));
                    if !matches {
                        new_replacements.push(replacement.clone());
                    }
                }
                None => new_replacements.push(replacement.clone()),
            }
        }
    }

    if new_replacements.is_empty() && suppress_match {
        None
    } else {
        keep(ctx, new_replacements)
    }
}

fn is_misspelled_word(ctx: &FilterCtx, s: &str) -> bool {
    // punctuation is not a word ("nervios, a")
    s.split_whitespace()
        .map(|token| token.trim_matches(|c: char| !c.is_alphanumeric()))
        .any(|token| !token.is_empty() && !is_known_word_ctx(ctx, token))
}

// ---------------------------------------------------------------------------
// find suggestions
// ---------------------------------------------------------------------------

const MAX_SUGGESTIONS: usize = 10;

fn find_suggestions(ctx: &mut FilterCtx, variant: FindSuggVariant) -> Option<JavaOutcome> {
    let word_from = ctx.arg("wordFrom")?;
    let desired_postag = ctx.arg("desiredPostag")?;
    let priority_postag = ctx.arg("priorityPostag");
    let remove_regex = ctx.arg("removeSuggestionsRegexp");
    let suppress_match = ctx
        .arg("suppressMatch")
        .map(|x| x.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let diacritics_mode = ctx.arg("Mode").map(|x| x == "diacritics").unwrap_or(false);

    let word: String = if word_from == "inmarker" {
        let mut w = ctx.matched_text.replace(' ', "");
        w
    } else {
        let pos = ctx.get_position(&word_from)?;
        ctx.token_at_matched(pos.checked_sub(1)?)?.to_string()
    };

    let _ = (&desired_postag, &priority_postag, &remove_regex);
    let desired_re = ctx.regex_arg("desiredPostag")?;
    let priority_re = ctx.regex_arg("priorityPostag");
    let remove_re = ctx.regex_arg("removeSuggestionsRegexp");

    let is_word_capitalized = is_capitalized(&word);
    let is_word_allupper = is_all_uppercase(&word);

    // If the original word (tagged standalone) meets the requirement:
    // in diacritics mode, suppress the match.
    let original_matches = ctx
        .tagger
        .get_tags_with_options(&word, Some(false), Some(false))
        .any(|data| matches_full_regex(&desired_re, data.pos().as_str()));
    if original_matches && diacritics_mode {
        return None;
    }

    let mut replacements: Vec<String> = Vec::new();
    let mut n_priority = 0;
    let mut replacements2: Vec<String> = Vec::new();
    let mut used_lemmas: Vec<String> = Vec::new();

    let suggestions = spelling_suggestions(ctx, variant, &word);
    if std::env::var("CORYLUS_GRAMMAR_DEBUG_FILTER").is_ok() {
        eprintln!(
            "FindSuggestions: word={:?} candidates={:?}",
            word,
            &suggestions.iter().take(15).cloned().collect::<Vec<_>>()
        );
    }

    for suggestion in suggestions {
        if replacements.len() >= 2 * MAX_SUGGESTIONS {
            break;
        }
        let cleaned = suggestion.clone();
        let analyzed: Vec<(String, String)> = ctx
            .tagger
            .get_tags_with_options(&cleaned, Some(false), Some(false))
            .map(|data| {
                (
                    data.lemma().as_str().to_string(),
                    data.pos().as_str().to_string(),
                )
            })
            .collect();

        let mut used = false;
        if suggestion != word {
            let matches = analyzed
                .iter()
                .any(|(_, pos)| matches_full_regex(&desired_re, pos));
            if matches
                && !replacements.contains(&suggestion)
                && !replacements.contains(&suggestion.to_lowercase())
                && (!diacritics_mode
                    || remove_diacritics(&suggestion).to_lowercase()
                        == remove_diacritics(&word).to_lowercase())
                && remove_re
                    .as_ref()
                    .map(|re| !matches_full_regex(re, &suggestion))
                    .unwrap_or(true)
            {
                let mut replacement = suggestion.clone();
                if is_word_allupper {
                    replacement = replacement.to_uppercase();
                }
                if is_word_capitalized {
                    replacement = uppercase_first(&replacement);
                }
                let has_priority = priority_re
                    .as_ref()
                    .map(|re| {
                        analyzed
                            .iter()
                            .any(|(_, pos)| matches_full_regex(re, pos))
                    })
                    .unwrap_or(false);
                if has_priority {
                    replacements.insert(n_priority, replacement);
                    n_priority += 1;
                } else {
                    replacements.push(replacement);
                }
                used = true;
            }
        }

        // try with the synthesizer, which LT's English filter does not have
        if !used && variant != FindSuggVariant::En {
            if let Some(synth) = ctx.synth {
                if !synth.is_empty() {
                    let mut synth_forms: Vec<String> = Vec::new();
                    for (lemma, _) in &analyzed {
                        if used_lemmas.contains(lemma) {
                            continue;
                        }
                        used_lemmas.push(lemma.clone());
                        for form in synth.synthesize_regex(lemma, &desired_re) {
                            if !synth_forms.contains(&form) {
                                synth_forms.push(form);
                            }
                        }
                    }
                    for mut form in synth_forms {
                        if is_word_allupper {
                            form = form.to_uppercase();
                        }
                        if is_word_capitalized {
                            form = uppercase_first(&form);
                        }
                        replacements2.push(form);
                    }
                }
            }
        }
    }

    let match_contains_finished = ctx
        .replacements
        .iter()
        .any(|k| !k.to_lowercase().contains("{suggestion}"));

    if diacritics_mode && replacements.is_empty() && !match_contains_finished {
        return None;
    }
    if replacements.len() + replacements2.len() == 0 && suppress_match && !match_contains_finished {
        return None;
    }

    // build the definitive replacements
    let mut definitive: Vec<String> = Vec::new();
    let mut replacements_used = false;
    for s in &ctx.replacements {
        if s.contains("{suggestion}") || s.contains("{Suggestion}") || s.contains("{SUGGESTION}") {
            replacements_used = true;
            for s2 in &replacements {
                if definitive.len() >= MAX_SUGGESTIONS {
                    break;
                }
                let new = if s.contains("{suggestion}") {
                    s.replace("{suggestion}", s2)
                } else if s.contains("{Suggestion}") {
                    s.replace("{Suggestion}", &uppercase_first(s2))
                } else {
                    s.replace("{SUGGESTION}", &s2.to_uppercase())
                };
                if !definitive.contains(&new) {
                    definitive.push(new);
                }
            }
        } else if !definitive.contains(s) {
            definitive.push(s.clone());
        }
    }
    if !replacements_used {
        if replacements.is_empty() {
            replacements2.sort_by_key(|w| {
                let d = osa_distance(&word.to_lowercase(), &w.to_lowercase());
                if d > 4 {
                    8
                } else {
                    d
                }
            });
            for replacement in &replacements2 {
                if !replacements.contains(replacement) && !definitive.contains(replacement) {
                    replacements.push(replacement.clone());
                }
            }
        }
        for replacement in &replacements {
            if definitive.len() >= MAX_SUGGESTIONS {
                break;
            }
            if !definitive.contains(replacement) {
                definitive.push(replacement.clone());
            }
        }
    }

    definitive.retain(|x| x != &ctx.matched_text);
    definitive.dedup();

    // shortcut: LT keeps the match when only synthesized forms were found, but it finds fewer
    // than we do ("He de Han"); port its candidates for known words if a rule needs that match
    if definitive.is_empty() && suppress_match {
        return None;
    }

    keep(ctx, definitive)
}

/// `getSpellingSuggestions`: near words from the speller dictionary.
fn spelling_suggestions(ctx: &FilterCtx, variant: FindSuggVariant, word: &str) -> Vec<String> {
    let speller = match ctx.data.speller.as_ref() {
        Some(s) if !s.is_empty() => s,
        _ => return Vec::new(),
    };

    if variant == FindSuggVariant::Es && speller.ignore_diacritics {
        // LT asks its speller at distance 1, where accents cost nothing
        speller.find_similar_ignoring_diacritics(word, 1)
    } else if variant == FindSuggVariant::En {
        // LT asks its speller at distance 1, which ignores frequencies here
        let mut similar = speller.find_similar(word, 1);
        similar.sort();
        similar
    } else {
        speller.find_similar(word, 2)
    }
}

// ---------------------------------------------------------------------------
// advanced synthesizer
// ---------------------------------------------------------------------------

fn advanced_synthesizer(
    ctx: &mut FilterCtx,
    replacements: Vec<String>,
) -> Option<JavaOutcome> {
    let postag_select = ctx.arg("postagSelect")?;
    let lemma_select = ctx.arg("lemmaSelect")?;
    let postag_from_str = ctx.arg("postagFrom")?;
    let lemma_from_str = ctx.arg("lemmaFrom")?;
    let new_lemma = ctx.arg("newLemma").unwrap_or_default();
    let postag_replace = ctx.arg("postagReplace");

    let tokens: Vec<(Span, &str, bool, Vec<(String, String)>)> = {
        let raw = ctx.matched_token_refs();
        raw.iter()
            .map(|t| {
                (
                    t.span().clone(),
                    t.word().as_str(),
                    t.has_space_before(),
                    t.word()
                        .tags()
                        .iter()
                        .map(|d| {
                            (
                                d.lemma().as_str().to_string(),
                                d.pos().as_str().to_string(),
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    };

    let resolve_pos = |spec: &str, span: &Span| -> Option<usize> {
        if spec.starts_with("marker") {
            let mut pos = 0;
            while pos < tokens.len() && tokens[pos].0.byte().start < span.byte().start {
                pos += 1;
            }
            pos += 1;
            if spec.len() > "marker".len() {
                let off: usize = spec.trim_start_matches("marker").parse().ok()?;
                pos += off;
            }
            Some(pos)
        } else {
            spec.parse().ok()
        }
    };

    let span = ctx.span.clone();
    let postag_from = resolve_pos(&postag_from_str, &span)?;
    let lemma_from = resolve_pos(&lemma_from_str, &span)?;
    if postag_from < 1 || postag_from > tokens.len() || lemma_from < 1 || lemma_from > tokens.len()
    {
        return Some(JavaOutcome {
            span,
            replacements,
            message: None,
        });
    }

    let _ = (&postag_select, &lemma_select);
    let lemma_re = ctx.regex_arg("lemmaSelect")?;
    let postag_re = ctx.regex_arg("postagSelect")?;

    let analyzed_of = |idx: usize| -> Vec<(String, String)> {
        tokens[idx - 1].3.clone()
    };

    let pick = |analyzed: &[(String, String)], re: &Regex| -> Option<(String, String)> {
        analyzed
            .iter()
            .find(|(_, pos)| re.is_match(pos))
            .cloned()
            .or_else(|| analyzed.first().cloned())
    };

    let lemma_analyzed = analyzed_of(lemma_from);
    let (original_lemma, original_postag) = pick(&lemma_analyzed, &lemma_re)?;
    let postag_analyzed = analyzed_of(postag_from);
    let (_, mut desired_postag) = pick(&postag_analyzed, &postag_re)?;

    let desired_lemma = if new_lemma.is_empty() {
        original_lemma.clone()
    } else {
        new_lemma
    };

    if let Some(replace) = &postag_replace {
        desired_postag = composite_postag(
            &lemma_re,
            &postag_re,
            &original_postag,
            &desired_postag,
            replace,
        );
    }

    let synth = ctx.synth?;
    let synth_re = Regex::new(desired_postag.clone());
    if synth_re.try_compile().is_err() {
        return Some(JavaOutcome {
            span,
            replacements,
            message: None,
        });
    }
    let forms = synth.synthesize_regex(&desired_lemma, &synth_re);
    if forms.is_empty() {
        // Java returns the original match unchanged
        return Some(JavaOutcome {
            span,
            replacements,
            message: None,
        });
    }

    let source_word = tokens[lemma_from - 1].1;
    let is_cap = is_capitalized(source_word);
    let is_upper = is_all_uppercase(source_word);

    let mut out: Vec<String> = Vec::new();
    let mut suggestion_used = false;
    for r in &replacements {
        for form in &forms {
            let mut form = form.clone();
            if is_cap {
                form = uppercase_first(&form);
            }
            if is_upper {
                form = form.to_uppercase();
            }
            if r.contains("{suggestion}")
                || r.contains("{Suggestion}")
                || r.contains("{SUGGESTION}")
            {
                suggestion_used = true;
            }
            let complete = r
                .replace("{suggestion}", &form)
                .replace("{Suggestion}", &uppercase_first(&form))
                .replace("{SUGGESTION}", &form.to_uppercase());
            if !out.contains(&complete) {
                out.push(complete);
            }
        }
    }
    if !suggestion_used {
        out.extend(forms.iter().cloned());
    }
    // adapt the case of suggestions to the matched text (Language.adaptSuggestion)
    let matched = ctx.matched_text.clone();
    let out: Vec<String> = out
        .into_iter()
        .map(|x| adapt_case_str(&x, &matched))
        .collect();

    Some(JavaOutcome {
        span,
        replacements: out,
        message: None,
    })
}

fn adapt_case_str(input: &str, sample: &str) -> String {
    let first_upper = sample
        .chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false);
    if first_upper {
        let has_lower = sample.chars().any(|c| c.is_lowercase());
        let count = sample.chars().count();
        if count > 1 && !has_lower {
            input.to_uppercase()
        } else {
            uppercase_first(input)
        }
    } else {
        input.to_string()
    }
}

/// `getCompositePostag`: replace `\aN` / `\bN` group references.
fn composite_postag(
    lemma_re: &Regex,
    postag_re: &Regex,
    original_postag: &str,
    desired_postag: &str,
    postag_replace: &str,
) -> String {
    let mut result = postag_replace.to_string();
    if let (Some(caps_a), Some(caps_b)) = (
        lemma_re.captures(original_postag),
        postag_re.captures(desired_postag),
    ) {
        let groups_a = lemma_re.captures_len();
        for i in 1..groups_a {
            if let Some(g) = caps_a.get(i) {
                result = result.replace(&format!("\\a{}", i), g.as_str());
            }
        }
        let groups_b = postag_re.captures_len();
        for i in 1..groups_b {
            if let Some(g) = caps_b.get(i) {
                result = result.replace(&format!("\\b{}", i), g.as_str());
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------
// partial pos tag
// ---------------------------------------------------------------------------

fn partial_pos_tag(ctx: &mut FilterCtx, replacements: Vec<String>) -> Option<JavaOutcome> {
    let no: usize = ctx.arg("no")?.parse().ok()?;
    let regexp = ctx.arg("regexp")?;
    let required = ctx.arg("postag_regexp")?;
    let negate_pos = ctx.args_contains("negate_pos");
    let two_groups = ctx.args_contains("two_groups_regexp");
    let prefix = ctx.arg("prefix").unwrap_or_default();
    let suffix = ctx.arg("suffix").unwrap_or_default();

    let tokens = ctx.matched_token_refs();
    let token = tokens.get(no.checked_sub(1)?)?;
    let token_str = format!("{}{}{}", prefix, token.word().as_str(), suffix);

    let re = ctx.regex_arg("regexp")?;
    let caps = re.captures(&token_str)?;

    let partial = if two_groups {
        format!(
            "{}{}",
            caps.get(1).map(|x| x.as_str()).unwrap_or(""),
            caps.get(2).map(|x| x.as_str()).unwrap_or("")
        )
    } else {
        caps.get(1).map(|x| x.as_str()).unwrap_or("").to_string()
    };

    let required_re = ctx.regex_arg("postag_regexp")?;

    let mut postag_count = 0;
    let mut any_match = false;
    let mut negated_reject = false;
    for data in ctx
        .tagger
        .get_tags_with_options(&partial, Some(false), Some(false))
    {
        let pos = data.pos().as_str();
        if pos != "UNKNOWN" {
            postag_count += 1;
            if required_re.is_match(pos) {
                if negate_pos {
                    negated_reject = true;
                    break;
                }
                any_match = true;
            }
        }
    }

    if negated_reject {
        return None;
    }
    if any_match || (negate_pos && postag_count > 0) {
        keep(ctx, replacements)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// add commas
// ---------------------------------------------------------------------------

fn add_commas(ctx: &mut FilterCtx) -> Option<JavaOutcome> {
    let suggest_semicolon = ctx
        .arg("suggestSemicolon")
        .map(|x| x.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let tokens = ctx.sentence_tokens();
    let mut postag_from = 1;
    while postag_from < tokens.len()
        && tokens[postag_from].span().byte().start < ctx.span.byte().start
    {
        postag_from += 1;
    }
    let mut postag_to = postag_from;
    while postag_to < tokens.len() && tokens[postag_to].span().byte().end < ctx.span.byte().end {
        postag_to += 1;
    }

    let is_punct = |s: &str| {
        s.chars().count() == 1
            && s.chars()
                .next()
                .map(|c| c.is_ascii_punctuation())
                .unwrap_or(false)
    };
    let opening_quote =
        |s: &str| s.chars().count() == 1 && "«“\"‘'„¿¡".contains(s.chars().next().unwrap());

    let before_ok = postag_from == 1
        || is_punct(tokens[postag_from - 1].word().as_str())
        || is_capitalized(tokens[postag_from].word().as_str());
    let after_ok = postag_to + 1 <= tokens.len() - 1
        && is_punct(tokens[postag_to + 1].word().as_str())
        && !(tokens[postag_to + 1].has_space_before()
            && opening_quote(tokens[postag_to + 1].word().as_str()));

    if before_ok && after_ok {
        return None;
    }

    let matched_slice = ctx.sentence.slice(ctx.span.clone()).to_string();

    if suggest_semicolon && tokens[postag_from - 1].word().as_str() == "," && !after_ok {
        let span = Span::from_positions(
            tokens[postag_from - 1].span().start(),
            tokens[postag_to].span().end(),
        );
        Some(JavaOutcome {
            span,
            replacements: vec![
                format!("; {},", matched_slice),
                format!(", {},", matched_slice),
            ],
            message: None,
        })
    } else if before_ok && !after_ok {
        let span = Span::from_positions(tokens[postag_to].span().start(), ctx.span.end());
        Some(JavaOutcome {
            span,
            replacements: vec![format!("{},", tokens[postag_to].word().as_str())],
            message: None,
        })
    } else if !before_ok && after_ok {
        let mut start = tokens[postag_from].span().start();
        if tokens[postag_from].has_space_before() {
            start = Position {
                byte: start.byte.saturating_sub(1),
                char: start.char.saturating_sub(1),
            };
        }
        let span = Span::from_positions(start, tokens[postag_from].span().end());
        Some(JavaOutcome {
            span,
            replacements: vec![format!(", {}", tokens[postag_from].word().as_str())],
            message: None,
        })
    } else {
        let mut start = tokens[postag_from].span().start();
        if tokens[postag_from].has_space_before() {
            start = Position {
                byte: start.byte.saturating_sub(1),
                char: start.char.saturating_sub(1),
            };
        }
        let span = Span::from_positions(start, tokens[postag_to].span().end());
        Some(JavaOutcome {
            span,
            replacements: vec![format!(", {},", matched_slice)],
            message: None,
        })
    }
}

// ---------------------------------------------------------------------------
// convert to sentence case
// ---------------------------------------------------------------------------

fn convert_to_sentence_case(ctx: &mut FilterCtx) -> Option<JavaOutcome> {
    let tokens = ctx.sentence_tokens();
    let pattern_token_pos = ctx.pattern_token_pos();

    let mut replacement = String::new();
    let mut original = String::new();
    let mut first_done = false;

    for (i, token) in tokens.iter().enumerate().skip(pattern_token_pos) {
        if token.span().byte().start < ctx.span.byte().start
            || token.span().byte().end > ctx.span.byte().end
        {
            continue;
        }
        let token_str = token.word().as_str();
        let mut normalized = token_str.to_lowercase();

        if let Some(next) = tokens.get(i + 1) {
            if next.word().as_str() == "." {
                if normalized.chars().count() == 1 {
                    normalized = normalized.to_uppercase();
                } else if normalized == "corp" {
                    normalized = "Corp".to_string();
                }
            }
        }

        let token_capitalized = uppercase_first(&normalized);
        if !first_done
            && !is_punct_single(token_str)
            && !token_str.is_empty()
        {
            first_done = true;
            replacement.push_str(&token_capitalized);
            original.push_str(token_str);
        } else {
            if token.has_space_before() {
                replacement.push(' ');
                original.push(' ');
            }
            replacement.push_str(&normalized);
            original.push_str(token_str);
        }
    }

    if replacement == original {
        return None;
    }

    keep(ctx, vec![replacement])
}

fn is_punct_single(s: &str) -> bool {
    s.chars().count() == 1
        && s.chars()
            .next()
            .map(|c| c.is_ascii_punctuation())
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// confusion check / diacritics check
// ---------------------------------------------------------------------------

fn confusion_check(
    ctx: &mut FilterCtx,
    replacements: Vec<String>,
    diacritics: bool,
) -> Option<JavaOutcome> {
    let postag = ctx.arg("postag")?;
    let original_form = ctx.arg("form")?;
    let is_all_upper = is_all_uppercase(&original_form);
    let is_cap = is_capitalized(&original_form);
    let form = original_form.to_lowercase();

    let gendernumber_from = ctx.arg("gendernumberFrom");

    let mut desired: Option<&'static str> = None;
    if let Some(gn) = &gendernumber_from {
        let i: usize = gn.parse().ok()?;
        let tokens = ctx.matched_token_refs();
        let atr = tokens.get(i.checked_sub(1)?)?;
        let tag_matches = |re: &str| {
            let regex = Regex::new(re.to_string());
            atr.word()
                .tags()
                .iter()
                .any(|d| matches_full(&regex, d.pos().as_str()))
        };
        desired = if tag_matches("[NAPD].+MS.*|V.P..SM.") {
            Some("MS")
        } else if tag_matches("[NAPD].+MP.*|V.P..PM.") {
            Some("MP")
        } else if tag_matches("[NAPD].+FS.*|V.P..SF.") {
            Some("FS")
        } else if tag_matches("[NAPD].+FP.*|V.P..PF.") {
            Some("FP")
        } else if tag_matches("[NAPD].+CP.*|V.P..P.") {
            Some("CP")
        } else if tag_matches("[NAPD].+CS.*|V.P..S.") {
            Some("CS")
        } else {
            None
        };
    }

    let entry = ctx
        .data
        .confusion_pairs
        .as_ref()
        .and_then(|m| m.get(&form))?;

    let postag_re = Regex::new(postag.clone());
    if !entry.iter().any(|(_, pos)| matches_full(&postag_re, pos)) {
        return None;
    }

    let replacement = if let Some(gender) = desired {
        let first = entry.first()?;
        let pattern = match gender {
            "MS" => "NC[MC][SN]000|A..[MC][SN].|V.P..SM",
            "MP" => "NC[MC][PN]000|A..[MC][PN].|V.P..PM",
            "FS" => "NC[FC][SN]000|A..[FC][SN].|V.P..SF",
            "FP" => "NC[FC][PN]000|A..[FC][PN].|V.P..PF",
            "CP" => "NC[MFC][PN]000|A..[MFC][PN].|V.P..P.",
            "CS" => "NC[MFC][SN]000|A..[MFC][SN].|V.P..S.",
            _ => return None,
        };
        let pattern_re = Regex::new(pattern.to_string());
        if !matches_full(&pattern_re, &first.1) {
            return None;
        }
        first.0.clone()
    } else if gendernumber_from.is_none() {
        entry.first()?.0.clone()
    } else {
        return None;
    };

    let mut message = ctx.message.clone();
    let replaces_accent = crate::rule::filter_data::has_diacritics(&replacement)
        && !crate::rule::filter_data::has_diacritics(&form);
    if !replaces_accent {
        if diacritics {
            message = message.replace("s'escriu amb accent", "s'escriu d'una altra manera");
        } else {
            message = message.replace("se escribe con tilde", "se escribe de otra manera");
        }
    }

    let mut replacement = replacement;
    if is_all_upper {
        replacement = replacement.to_uppercase();
    }
    if is_cap {
        replacement = uppercase_first(&replacement);
    }

    let out: Vec<String> = replacements
        .iter()
        .map(|sugg| {
            sugg.replace("{suggestion}", &replacement)
                .replace("{Suggestion}", &uppercase_first(&replacement))
                .replace("{SUGGESTION}", &replacement.to_uppercase())
        })
        .collect();

    Some(JavaOutcome {
        span: ctx.span.clone(),
        replacements: out,
        message: Some(message),
    })
}

// ---------------------------------------------------------------------------
// pt: regular/irregular participle
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// wave 2: fr / pt / number families / de
// ---------------------------------------------------------------------------

fn number_in_word(ctx: &mut FilterCtx, replacements: Vec<String>) -> Option<JavaOutcome> {
    let word = ctx.arg("word")?;
    let replacing_zero_o = word.replace('0', "o");
    let without_digits: String = word.chars().filter(|c| !c.is_ascii_digit()).collect();

    let mut out = Vec::new();
    if is_known_word_ctx(ctx, &replacing_zero_o) && word != replacing_zero_o {
        out.push(replacing_zero_o);
    }
    if is_known_word_ctx(ctx, &without_digits) {
        out.push(without_digits.clone());
    }
    if out.is_empty() {
        if let Some(speller) = ctx.data.speller.as_ref() {
            out = speller.find_similar(&without_digits, 2);
        }
    }
    if out.is_empty() {
        None
    } else {
        keep(ctx, out)
    }
}

fn text_to_number(
    ctx: &mut FilterCtx,
    lang: TextNumberLang,
    replacements: Vec<String>,
) -> Option<JavaOutcome> {
    fn table(lang: TextNumberLang) -> (Vec<(&'static str, f32)>, Vec<(&'static str, f32)>) {
        let numbers = match lang {
            TextNumberLang::Es => vec![
                ("cero", 0.0), ("medio", 0.5), ("un", 1.0), ("uno", 1.0), ("una", 1.0),
                ("dos", 2.0), ("tres", 3.0), ("cuatro", 4.0), ("cinco", 5.0), ("seis", 6.0),
                ("siete", 7.0), ("ocho", 8.0), ("nueve", 9.0), ("diez", 10.0), ("once", 11.0),
                ("doce", 12.0), ("trece", 13.0), ("catorce", 14.0), ("quince", 15.0),
                ("dieciséis", 16.0), ("diecisiete", 17.0), ("dieciocho", 18.0),
                ("diecinueve", 19.0), ("veinte", 20.0), ("veintiuno", 21.0), ("veintidós", 22.0),
                ("veintitrés", 23.0), ("veinticuatro", 24.0), ("veinticinco", 25.0),
                ("veintiséis", 26.0), ("veintisiete", 27.0), ("veintiocho", 28.0),
                ("veintinueve", 29.0), ("treinta", 30.0), ("cuarenta", 40.0), ("cincuenta", 50.0),
                ("sesenta", 60.0), ("setenta", 70.0), ("ochenta", 80.0), ("noventa", 90.0),
                ("cien", 100.0), ("ciento", 100.0), ("doscientos", 200.0), ("trescientos", 300.0),
                ("cuatrocientos", 400.0), ("quinientos", 500.0), ("seiscientos", 600.0),
                ("setecientos", 700.0), ("ochocientos", 800.0), ("novecientos", 900.0),
                ("doscientas", 200.0), ("trescientas", 300.0), ("cuatrocientas", 400.0),
                ("quinientas", 500.0), ("seiscientas", 600.0), ("setecientas", 700.0),
                ("ochocientas", 800.0), ("novecientas", 900.0),
            ],
        };
        let multipliers = match lang {
            TextNumberLang::Es => vec![
                ("mil", 1000.0), ("millón", 1_000_000.0), ("millones", 1_000_000.0),
                ("billón", 10.0e12), ("billones", 10.0e12),
                ("trillón", 10.0e18), ("trillones", 10.0e18),
            ],
        };
        (numbers, multipliers)
    }

    let (numbers, multipliers) = table(lang);
    let lookup = |w: &str| -> Option<f32> {
        numbers
            .iter()
            .find(|(k, _)| *k == w)
            .map(|(_, v)| *v)
            .or_else(|| multipliers.iter().find(|(k, _)| *k == w).map(|(_, v)| *v))
    };
    let is_multiplier = |w: &str| multipliers.iter().any(|(k, _)| *k == w);
    let is_comma = |w: &str| matches!(lang, TextNumberLang::Es) && (w == "comma" || w == "coma");

    let tokens = ctx.matched_token_refs();
    let mut total = 0f32;
    let mut current = 0f32;
    let mut total_decimal = 0f32;
    let mut current_decimal = 0f32;
    let mut added_zeros = 0u32;
    let mut percentage = false;
    let mut decimal = false;

    for (idx, token) in tokens.iter().enumerate() {
        let form = token.word().as_str().to_lowercase();
        if idx > 0 {
            let prev = tokens[idx - 1].word().as_str().to_lowercase();
            let percent_word = matches!(lang, TextNumberLang::Es)
                && form == "ciento"
                && prev == "por";
            if percent_word {
                percentage = true;
                break;
            }
        }
        if is_comma(&form) {
            decimal = true;
            continue;
        }
        let sub_forms: Vec<&str> = vec![form.as_str()];
        for sub in sub_forms {
            if let Some(v) = lookup(sub) {
                if !decimal {
                    if is_multiplier(sub) {
                        if current == 0.0 {
                            current = 1.0;
                        }
                        total += current * v;
                        current = 0.0;
                    } else {
                        current += v;
                    }
                } else if !is_multiplier(sub) {
                    let zeros = format_float(v, false).len() as u32;
                    current_decimal += v / 10f32.powi((added_zeros + zeros) as i32);
                    added_zeros += 1;
                }
            }
        }
    }
    total += current;
    total_decimal += current_decimal;
    total = total + current_decimal;

    let sugg = format_float(total, percentage);
    let mut out = replacements;
    out.push(sugg);
    keep(ctx, out)
}

/// Java `String.format("%s", float)` close enough: integers without decimals.
fn format_float(d: f32, percentage: bool) -> String {
    let mut result = if d == d.trunc() && d.abs() < 1e15 {
        format!("{}", d.trunc() as i64)
    } else {
        format!("{}", d)
    };
    if percentage {
        result.push('\u{202F}');
        result.push('%');
    }
    result
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// wave 2: PostponedAdjectiveConcordance (fr / es / ca), parametric port
// ---------------------------------------------------------------------------

struct AdjPatterns {
    nom: &'static str,
    nom_ms: &'static str,
    nom_fs: &'static str,
    nom_mp: &'static str,
    nom_mn: &'static str,
    nom_fp: &'static str,
    nom_cs: &'static str,
    nom_cp: &'static str,
    nom_det: &'static str,
    gn_: &'static str,
    gn_ms: &'static str,
    gn_fs: &'static str,
    gn_mp: &'static str,
    gn_fp: &'static str,
    gn_cs: &'static str,
    gn_cp: &'static str,
    det: &'static str,
    det_cs: &'static str,
    det_ms: &'static str,
    det_fs: &'static str,
    det_mp: &'static str,
    det_fp: &'static str,
    det_cp: &'static str,
    gn_ms_full: &'static str,
    gn_fs_full: &'static str,
    gn_mp_full: &'static str,
    gn_fp_full: &'static str,
    gn_cp_full: &'static str,
    gn_cs_full: &'static str,
    adj: &'static str,
    adj_ms: &'static str,
    adj_fs: &'static str,
    adj_mp: &'static str,
    adj_fp: &'static str,
    adj_cp: &'static str,
    adj_cs: &'static str,
    adj_mn: &'static str,
    adj_fn: &'static str,
    adj_s: &'static str,
    adj_p: &'static str,
    adj_m: &'static str,
    adj_f: &'static str,
    adverb: &'static str,
    conj: &'static str,
    punct: &'static str,
    loc_adv: &'static str,
    accepted_adverbs: &'static str,
    coordination: &'static str,
    keep_count: &'static str,
    keep_count2: &'static str,
    stop_count: &'static str,
    prepositions: &'static str,
    level_prep: &'static str,
    verb: &'static str,
    gv: &'static str,
    plus_word: &'static str,
    /// es/ca: prepend ", original" and shift the span one char left
    add_comma_variant: bool,
    /// synth postags used to build the suggestions
    synth_adj_cs: &'static str,
    synth_adj_cp: &'static str,
    synth_adj_p: &'static str,
    synth_adj_ms: &'static str,
    synth_adj_fs: &'static str,
    synth_adj_mp: &'static str,
    synth_adj_fp: &'static str,
}

const ES_ADJ: AdjPatterns = AdjPatterns {
    nom: "N.*",
    nom_ms: "N.MS.*|PI0MS000", nom_fs: "N.FS.*|PI0FS000", nom_mp: "N.MP.*",
    nom_mn: "N.MN.*", nom_fp: "N.FP.*", nom_cs: "N.CS.*", nom_cp: "N.CP.*",
    nom_det: "N.*|D[NDA0I].*|PI0[MF]S000",
    gn_: "_GN_.*", gn_ms: "_GN_MS", gn_fs: "_GN_FS", gn_mp: "_GN_MP", gn_fp: "_GN_FP",
    gn_cs: "_GN_[MF]S", gn_cp: "_GN_[MF]P",
    det: "D[NDA0IP].*", det_cs: "D[NDA0IP]0CS0", det_ms: "D[NDA0IP]0MS0",
    det_fs: "D[NDA0IP]0FS0", det_mp: "D[NDA0IP]0MP0", det_fp: "D[NDA0IP]0FP0",
    det_cp: "",
    gn_ms_full: "N.[MC][SN].*|A..[MC][SN].*|V.P..SM.?|PX.MS.*|D[NDA0I]0MS0|PI0MS000",
    gn_fs_full: "N.[FC][SN].*|A..[FC][SN].*|V.P..SF.?|PX.FS.*|D[NDA0I]0FS0|PI0FS000",
    gn_mp_full: "N.[MC][PN].*|A..[MC][PN].*|V.P..PM.?|PX.MP.*|D[NDA0I]0MP0",
    gn_fp_full: "N.[FC][PN].*|A..[FC][PN].*|V.P..PF.?|PX.FP.*|D[NDA0I]0FP0",
    gn_cp_full: "N.[FMC][PN].*|A..[FMC][PN].*|D[NDA0I]0[FM]P0",
    gn_cs_full: "N.[FMC][SN].*|A..[FMC][SN].*|D[NDA0I]0[FM]S0||PI0[MFC]S000",
    adj: "AQ.*|V.P.*|PX.*|.*LOC_ADJ.*",
    adj_ms: "A..[MC][SN].*|V.P..SM.?|PX.MS.*", adj_fs: "A..[FC][SN].*|V.P..SF.?|PX.FS.*",
    adj_mp: "A..[MC][PN].*|V.P..PM.?|PX.MP.*", adj_fp: "A..[FC][PN].*|V.P..PF.?|PX.FP.*",
    adj_cp: "A..C[PN].*", adj_cs: "A..C[SN].*", adj_mn: "", adj_fn: "",
    adj_s: "A...[SN].*|V.P..S..?|PX..S.*", adj_p: "A...[PN].*|V.P..P..?|PX..P.*",
    adj_m: "", adj_f: "",
    adverb: "R.|.*LOC_ADV.*", conj: "C.|.*LOC_CONJ.*", punct: "_PUNCT",
    loc_adv: ".*LOC_ADV.*", accepted_adverbs: "RG_before",
    coordination: "y|e|o|u|ni",
    keep_count: "A.*|N.*|D[NAIDP].*|SPS.*|SP:DA|.*LOC_ADV.*|V.P.*|_PUNCT.*|.*LOC_ADJ.*|PX.*|PI0.S000|UNKNOWN|V.N.{4}",
    keep_count2: ",|y|e|o|ni|u", stop_count: ";|lo",
    prepositions: "SP.*",
    level_prep: "de|del|en|sobre|a|entre|por|con|sin|contra|para",
    verb: "V.[^P].*|_GV_", gv: "_GV_", plus_word: "más",
    add_comma_variant: false,
    synth_adj_cs: "A..CP.", synth_adj_cp: "A..CS.", synth_adj_p: "A...P.|V.P..P.|PX..P.*",
    synth_adj_ms: "A..MS.|V.P..SM|PX.MS.*", synth_adj_fs: "A..FS.|V.P..SF|PX.FS.*",
    synth_adj_mp: "A..MP.|V.P..PM|PX.MP.*", synth_adj_fp: "A..FP.|V.P..PF|PX.FP.*",
};

fn postponed_adjective(
    ctx: &mut FilterCtx,
    lang: PostponedAdjLang,
    replacements: Vec<String>,
) -> Option<JavaOutcome> {
    let p: &AdjPatterns = match lang {
        PostponedAdjLang::Es => &ES_ADJ,
    };

    // the Spanish class differs from the other two in a few conditions
    let es = matches!(lang, PostponedAdjLang::Es);
    let tokens = ctx.sentence_tokens();
    let i = ctx.pattern_token_pos();
    if i >= tokens.len() {
        return None;
    }

    let pos_matches = |idx: usize, pattern: &str| -> bool {
        if pattern.is_empty() {
            return false;
        }
        let re = Regex::new(pattern.to_string());
        tokens
            .get(idx)
            .map(|t| {
                t.word()
                    .tags()
                    .iter()
                    .any(|d| matches_full(&re, d.pos().as_str()))
            })
            .unwrap_or(false)
    };
    let word_matches = |idx: usize, pattern: &str| -> bool {
        let re = Regex::new(pattern.to_string());
        tokens
            .get(idx)
            .map(|t| matches_full(&re, t.word().as_str()))
            .unwrap_or(false)
    };

    const MAX_LEVELS: usize = 4;
    let mut is_plural = true;
    let mut is_prev_noun = false;
    let mut can_be_ms = false;
    let mut can_be_fs = false;
    let mut can_be_mp = false;
    let mut can_be_fp = false;
    let mut can_be_p = false;
    let mut c_nms = [0usize; MAX_LEVELS];
    let mut c_nfs = [0usize; MAX_LEVELS];
    let mut c_nmp = [0usize; MAX_LEVELS];
    let mut c_nmn = [0usize; MAX_LEVELS];
    let mut c_nfp = [0usize; MAX_LEVELS];
    let mut c_ncs = [0usize; MAX_LEVELS];
    let mut c_ncp = [0usize; MAX_LEVELS];
    let mut c_dms = [0usize; MAX_LEVELS];
    let mut c_dfs = [0usize; MAX_LEVELS];
    let mut c_dmp = [0usize; MAX_LEVELS];
    let mut c_dfp = [0usize; MAX_LEVELS];
    let mut c_nt = [0usize; MAX_LEVELS];
    let mut c_n = [0usize; MAX_LEVELS];
    let mut c_d = [0usize; MAX_LEVELS];
    let mut level = 0usize;

    let mut adverb_appeared = false;
    let mut conjunction_appeared = false;
    let mut punctuation_appeared = false;

    macro_rules! keep_counting {
        ($idx:expr) => {{
            let idx = $idx;
            if word_matches(idx, p.level_prep) || tokens.get(idx).map(|t| t.word().as_str() == ".").unwrap_or(false) {
                true
            } else if (adverb_appeared && conjunction_appeared)
                || (adverb_appeared && punctuation_appeared)
                || (conjunction_appeared && punctuation_appeared)
                || (punctuation_appeared && pos_matches(idx, p.punct))
            {
                false
            } else {
                (pos_matches(idx, p.keep_count)
                    || word_matches(idx, p.keep_count2)
                    || pos_matches(idx, p.accepted_adverbs))
                    && !word_matches(idx, p.stop_count)
                    && (!pos_matches(idx, p.gv) || pos_matches(idx, p.gn_))
            }
        }};
    }

    macro_rules! update_apparitions {
        ($idx:expr) => {{
            let idx = $idx;
            conjunction_appeared |= pos_matches(idx, p.conj);
            if tokens.get(idx).map(|t| t.word().as_str() == "com").unwrap_or(false) {
                // skip
            } else if pos_matches(idx, p.nom) || pos_matches(idx, p.adj) {
                adverb_appeared = false;
                conjunction_appeared = false;
                punctuation_appeared = false;
            } else {
                adverb_appeared |= pos_matches(idx, p.adverb);
                punctuation_appeared |= pos_matches(idx, p.punct)
                    || tokens.get(idx).map(|t| t.word().as_str() == ",").unwrap_or(false);
            }
        }};
    }

    let mut j = 1usize;
    while i >= j && i - j > 0 && keep_counting!(i - j) && level < MAX_LEVELS {
        let idx = i - j;
        if !is_prev_noun {
            if pos_matches(idx, p.nom)
                || (idx >= 1
                    && !pos_matches(idx, p.nom)
                    && pos_matches(idx, p.adj)
                    && pos_matches(idx - 1, p.det))
            {
                if pos_matches(idx, p.gn_ms) {
                    c_nms[level] += 1;
                    can_be_ms = true;
                }
                if pos_matches(idx, p.gn_fs) {
                    c_nfs[level] += 1;
                    can_be_fs = true;
                }
                if pos_matches(idx, p.gn_mp) {
                    c_nmp[level] += 1;
                    can_be_mp = true;
                }
                if pos_matches(idx, p.gn_fp) {
                    c_nfp[level] += 1;
                    can_be_fp = true;
                }
            }
            if !pos_matches(idx, p.gn_) {
                if pos_matches(idx, p.nom_ms) {
                    c_nms[level] += 1;
                    can_be_ms = true;
                } else if pos_matches(idx, p.nom_fs) {
                    c_nfs[level] += 1;
                    can_be_fs = true;
                } else if pos_matches(idx, p.nom_mp) {
                    c_nmp[level] += 1;
                    can_be_mp = true;
                } else if pos_matches(idx, p.nom_mn) {
                    c_nmn[level] += 1;
                    can_be_ms = true;
                    can_be_mp = true;
                } else if pos_matches(idx, p.nom_fp) {
                    c_nfp[level] += 1;
                    can_be_fp = true;
                } else if pos_matches(idx, p.nom_cs) {
                    c_ncs[level] += 1;
                    can_be_ms = true;
                    can_be_fs = true;
                } else if pos_matches(idx, p.nom_cp) {
                    c_ncp[level] += 1;
                    can_be_fp = true;
                    can_be_mp = true;
                }
            }
        }
        if pos_matches(idx, p.nom) {
            c_nt[level] += 1;
            is_prev_noun = true;
        } else {
            is_prev_noun = false;
        }
        if pos_matches(idx, p.det_cs) {
            if pos_matches(idx + 1, p.nom_ms) {
                c_dms[level] += 1;
                can_be_ms = true;
            }
            if pos_matches(idx + 1, p.nom_fs) {
                c_dfs[level] += 1;
                can_be_fs = true;
            }
        }
        if pos_matches(idx, p.det_cp) {
            if pos_matches(idx + 1, p.nom_mp) {
                c_dms[level] += 1;
                can_be_mp = true;
            }
            if pos_matches(idx + 1, p.nom_fp) {
                c_dfs[level] += 1;
                can_be_fp = true;
            }
        }
        if !pos_matches(idx, p.adverb) {
            if pos_matches(idx, p.det_ms) {
                c_dms[level] += 1;
                can_be_ms = true;
            }
            if pos_matches(idx, p.det_fs) {
                c_dfs[level] += 1;
                can_be_fs = true;
            }
            if pos_matches(idx, p.det_mp) {
                c_dmp[level] += 1;
                can_be_mp = true;
            }
            if pos_matches(idx, p.det_fp) {
                c_dfp[level] += 1;
                can_be_fp = true;
            }
        }
        if idx >= 1
            && word_matches(idx, p.level_prep)
            && (es || pos_matches(idx, p.prepositions) && !pos_matches(idx, p.conj))
            && !word_matches(idx - 1, p.coordination)
            && !pos_matches(idx + 1, p.adverb)
        {
            level += 1;
        }
        if es && level > 0 && word_matches(idx, p.coordination) {
            // "de X y de Y": go on before the first preposition
            for k in (1..4).take_while(|k| idx > *k) {
                let before = idx - k;
                let counts = pos_matches(before, p.keep_count)
                    || word_matches(before, p.keep_count2)
                    || pos_matches(before, p.accepted_adverbs);
                if !counts || word_matches(before, p.stop_count) {
                    break;
                }
                if pos_matches(before, p.prepositions) {
                    j += k;
                    break;
                }
            }
        }
        update_apparitions!(i - j);
        j += 1;
    }
    level += 1;
    let level = level.min(MAX_LEVELS);

    let mut c_ntotal = 0;
    let mut c_dtotal = 0;
    for lvl in 0..level {
        c_n[lvl] = c_nms[lvl] + c_nfs[lvl] + c_nmp[lvl] + c_nfp[lvl] + c_ncs[lvl] + c_ncp[lvl] + c_nmn[lvl];
        c_d[lvl] = c_dms[lvl] + c_dfs[lvl] + c_dmp[lvl] + c_dfp[lvl];
        c_ntotal += c_n[lvl];
        c_dtotal += c_d[lvl];
        if pos_matches(i, p.adj_mp)
            && (c_n[lvl] > 1 || c_d[lvl] > 1)
            && (c_nms[lvl] + c_nmn[lvl] + c_nmp[lvl] + c_ncs[lvl] + c_ncp[lvl] + c_dms[lvl] + c_dmp[lvl]) > 0
            && (c_nfs[lvl] + c_nfp[lvl] <= c_nt[lvl])
        {
            return None;
        }
        if pos_matches(i, p.adj_fp)
            && (c_n[lvl] > 1 || c_d[lvl] > 1)
            && ((c_nms[lvl] + c_nmp[lvl] + c_nmn[lvl] + c_dms[lvl] + c_dmp[lvl]) == 0
                || (c_nt[lvl] > 0 && c_nfs[lvl] + c_nfp[lvl] >= c_nt[lvl]))
        {
            return None;
        }
        if c_n[lvl] + c_d[lvl] > 0 {
            is_plural = is_plural && c_d[lvl] > 1 && (es || level > 1);
            can_be_p = can_be_p || c_n[lvl] > 1;
        }
    }
    is_plural = is_plural
        || (i > 2
            && c_nmp[0] + c_nfp[0] + c_ncp[0] > 0
            && tokens.get(i - 2).map(|t| t.word().as_str() == ",").unwrap_or(false));
    if c_ntotal == 0 && c_dtotal == 0 {
        return None;
    }

    // select patterns by the adjective's own morphology
    let (subst_pattern, adj_pattern, gn_pattern) = if pos_matches(i, p.adj_cs) {
        (p.gn_cs_full, p.adj_s, p.gn_cs)
    } else if pos_matches(i, p.adj_cp) {
        (p.gn_cp_full, p.adj_p, p.gn_cp)
    } else if !p.adj_mn.is_empty() && pos_matches(i, p.adj_mn) {
        (p.gn_ms_full, p.adj_m, p.gn_ms)
    } else if !p.adj_fn.is_empty() && pos_matches(i, p.adj_fn) {
        (p.gn_fs_full, p.adj_fn, p.gn_fs)
    } else if pos_matches(i, p.adj_ms) {
        (p.gn_ms_full, p.adj_ms, p.gn_ms)
    } else if pos_matches(i, p.adj_fs) {
        (p.gn_fs_full, p.adj_fs, p.gn_fs)
    } else if pos_matches(i, p.adj_mp) {
        (p.gn_mp_full, p.adj_mp, p.gn_mp)
    } else if pos_matches(i, p.adj_fp) {
        (p.gn_fp_full, p.adj_fp, p.gn_fp)
    } else {
        return None;
    };

    // a previous agreeing noun cancels the match
    let mut j = 1usize;
    let mut keep_going = true;
    while i >= j && i - j > 0 && keep_going {
        let idx = i - j;
        if pos_matches(idx, p.nom_det) && pos_matches(idx, gn_pattern) {
            return None;
        } else if !pos_matches(idx, p.gn_) && pos_matches(idx, subst_pattern) {
            return None;
        }
        keep_going = !pos_matches(idx, p.nom_det);
        j += 1;
    }

    // context check on the previous token
    let prev_ok = (i >= 1 && pos_matches(i - 1, p.nom) && !pos_matches(i - 1, subst_pattern))
        || (i >= 1
            && pos_matches(i - 1, if es { p.adj } else { p.gn_ })
            && !pos_matches(i - 1, gn_pattern))
        || (i >= 1 && pos_matches(i - 1, p.adj) && !pos_matches(i - 1, adj_pattern))
        || (i > 2
            && pos_matches(i - 1, p.accepted_adverbs)
            && !pos_matches(i - 2, p.verb)
            && !pos_matches(i - 2, p.prepositions))
        || (i > 3
            && pos_matches(i - 1, p.loc_adv)
            && pos_matches(i - 2, p.loc_adv)
            && !pos_matches(i - 3, p.verb)
            && !pos_matches(i - 3, p.prepositions));
    if !prev_ok {
        return None;
    }

    if !(is_plural && pos_matches(i, p.adj_s)) {
        let mut j = 1usize;
        adverb_appeared = false;
        conjunction_appeared = false;
        punctuation_appeared = false;
        while i >= j && i - j > 0 && keep_counting!(i - j) && (level > 1 || j < 4) {
            let idx = i - j;
            if !pos_matches(idx, p.gn_)
                && pos_matches(idx, p.nom_det)
                && pos_matches(idx, subst_pattern)
            {
                return None;
            } else if pos_matches(idx, gn_pattern) {
                return None;
            }
            update_apparitions!(idx);
            j += 1;
        }
    }

    // synthesize the concordant forms
    let synth = ctx.synth?;
    let original_token = tokens.get(i)?.word().as_str().to_string();
    let lemma = tokens
        .get(i)?
        .word()
        .tags()
        .iter()
        .find(|d| {
            let re = Regex::new(p.adj.to_string());
            matches_full(&re, d.pos().as_str())
        })
        .map(|d| d.lemma().as_str().to_string())?;

    let mut suggestions: Vec<String> = Vec::new();
    let mut push = |tag: &str, suggs: &mut Vec<String>| {
        if tag.is_empty() {
            return;
        }
        let re = Regex::new(tag.to_string());
        for form in synth.synthesize_regex(&lemma, &re) {
            if !suggs.contains(&form) {
                suggs.push(form);
            }
        }
    };

    if !p.synth_adj_cs.is_empty() && pos_matches(i, p.adj_cs) {
        push(p.synth_adj_cs, &mut suggestions);
    }
    if !p.synth_adj_cp.is_empty() && suggestions.is_empty() && pos_matches(i, p.adj_cp) {
        push(p.synth_adj_cp, &mut suggestions);
    }
    if suggestions.is_empty() && is_plural {
        push(p.synth_adj_p, &mut suggestions);
    }
    if suggestions.is_empty() {
        if can_be_ms && !is_plural {
            push(p.synth_adj_ms, &mut suggestions);
        }
        if can_be_fs && !is_plural {
            push(p.synth_adj_fs, &mut suggestions);
        }
        if can_be_mp {
            push(p.synth_adj_mp, &mut suggestions);
        }
        if can_be_fp {
            push(p.synth_adj_fp, &mut suggestions);
        }
        if can_be_ms && (is_plural || can_be_p) {
            push(p.synth_adj_mp, &mut suggestions);
        }
        if can_be_fs && !can_be_ms && (is_plural || can_be_p) {
            push(p.synth_adj_fp, &mut suggestions);
        }
    }

    let lower_original = original_token.to_lowercase();
    suggestions.retain(|s| *s != lower_original);

    if p.add_comma_variant || ctx.args_get("addComma").map_or(false, |v| v == "true") {
        let mut definitive: Vec<String> = Vec::new();
        definitive.push(format!(", {}", original_token));
        for s in &suggestions {
            definitive.push(format!(" {}", s));
        }
        let mut span = ctx.span.clone();
        let s = span.start();
        let base = ctx.sentence.span().start();
        // LT also marks the character before, the space
        if s.char > base.char {
            let before = &ctx.sentence.text()[..s.byte - base.byte];
            let byte = s.byte - before.chars().last().map_or(0, char::len_utf8);
            span.set_start(crate::types::Position { byte, char: s.char - 1 });
        }
        return Some(JavaOutcome {
            span,
            replacements: definitive,
            message: None,
        });
    }

    if suggestions.is_empty() {
        None
    } else {
        keep(ctx, suggestions)
    }
    .or_else(|| keep(ctx, replacements))
}

// ===== English AdverbFilter =====

fn adverb2adj(adverb: &str) -> Option<&'static str> {
    Some(match adverb {
        "well" => "good",
        "fast" | "hard" | "late" | "early" | "daily" | "straight" => adverb_per(adverb),
        "simply" => "simple",
        "cheaply" => "cheap",
        "quickly" => "quick",
        "slowly" => "slow",
        "easily" => "easy",
        "angrily" => "angry",
        "happily" => "happy",
        "luckily" => "lucky",
        "terribly" => "terrible",
        "tragically" => "tragic",
        "economically" => "economic",
        "greatly" => "great",
        "highly" => "high",
        "generally" => "general",
        "differently" => "different",
        "rightly" => "right",
        "largely" => "large",
        "really" => "real",
        "philosophically" => "philosophical",
        "directly" => "direct",
        "clearly" => "clear",
        "merely" => "mere",
        "exactly" => "exact",
        "recently" => "recent",
        "rapidly" => "rapid",
        "suddenly" => "sudden",
        "extremely" => "extreme",
        "properly" => "proper",
        "politically" => "political",
        "probably" => "probable",
        "self-consciously" => "self-conscious",
        "successfully" => "successful",
        "unusually" => "unusual",
        "obviously" => "obvious",
        "currently" => "current",
        "residentially" => "residential",
        "fully" => "full",
        "accidentally" => "accidental",
        "medicinally" => "medicinal",
        "automatically" => "automatic",
        "completely" => "complete",
        "chronologically" => "chronological",
        "accurately" => "accurate",
        "necessarily" => "necessary",
        "temporarily" => "temporary",
        "significantly" => "significant",
        "hastily" => "hasty",
        "immediately" => "immediate",
        "rarely" => "rare",
        "totally" => "total",
        "literally" => "literal",
        "gently" => "gentle",
        "finally" => "final",
        "increasingly" => "increasing",
        "decreasingly" => "decreasing",
        "considerably" => "considerable",
        "effectively" => "effective",
        "briefly" => "brief",
        "exceedingly" => "exceeding",
        "physically" => "physical",
        "enthusiastically" => "enthusiastic",
        "incredibly" => "incredible",
        "permanently" => "permanent",
        "entirely" => "entire",
        "surely" => "sure",
        "positively" => "positive",
        "negatively" => "negative",
        "devastatingly" => "devastating",
        "relatively" => "relative",
        "absolutely" => "absolute",
        "socially" => "social",
        "industriously" => "industrious",
        "solely" => "sole",
        "asynchronously" => "asynchronous",
        "fortunately" => "fortunate",
        "unfortunately" => "unfortunate",
        "ideally" => "ideal",
        "privately" => "private",
        "unreasonably" => "unreasonable",
        "personally" => "personal",
        "basically" => "basic",
        "definitely" => "definite",
        "potentially" => "potential",
        "manually" => "manual",
        "continuously" => "continuous",
        "sadly" => "sad",
        "eventually" => "eventual",
        "possibly" => "possible",
        "visually" => "visual",
        "predominantly" | "predominately" => "predominant",
        "quietly" => "quiet",
        "slightly" => "slight",
        "cleverly" => "clever",
        "roughly" => "rough",
        "environmentally" => "environmental",
        "geographically" => "geographical",
        "usually" => "usual",
        "normally" => "normal",
        "deliciously" => "delicious",
        "steadily" => "steady",
        "actively" => "active",
        "schematically" => "schematic",
        "mindfully" => "mindful",
        "statistically" => "statistical",
        "culturally" => "cultural",
        "vicariously" => "vicarious",
        "vividly" => "vivid",
        "partially" | "partly" => "partial",
        "seriously" => "serious",
        "non-verbally" => "non-verbal",
        "nonverbally" => "nonverbal",
        "verbally" => "verbal",
        "shortly" => "short",
        "mildly" => "mild",
        "secretly" => "secret",
        "especially" => "especial",
        "specially" => "special",
        "previously" => "previous",
        "whitely" => "white",
        "traditionally" => "traditional",
        "individually" => "individual",
        "carefully" => "careful",
        "essentially" => "essential",
        "originally" => "original",
        "alarmingly" => "alarming",
        "newly" => "new",
        "wrongfully" => "wrongful",
        "structurally" => "structural",
        "globally" => "global",
        "pacifically" => "pacific",
        "seemingly" => "seeming",
        "seamlessly" => "seamless",
        "sustainably" => "sustainable",
        "momentarily" => "momentary",
        "coldly" => "cold",
        "densely" => "dense",
        "grimly" => "grim",
        "calmly" => "calm",
        "racially" => "racial",
        "widely" => "wide",
        "heavily" => "heavy",
        "authentically" => "authentic",
        "honestly" => "honest",
        "desperately" => "desperate",
        "immensely" => "immense",
        "apparently" => "apparent",
        "straightforwardly" => "straightforward",
        "anatomically" => "anatomical",
        "uniquely" => "unique",
        "systemically" => "systemic",
        "jokily" => "jokey",
        "critically" => "critical",
        "equally" => "equal",
        "strongly" => "strong",
        "purposely" => "intentional",
        "thoroughly" => "thorough",
        "outwardly" | "outwards" => "outward",
        "horizontally" => "horizontal",
        "vertically" => "vertical",
        "technically" => "technical",
        "swiftly" => "swift",
        "accessibly" => "accessible",
        "occasionally" => "occasional",
        "specifically" => "specific",
        "subtly" => "subtle",
        "actually" => "actual",
        "particularly" => "particular",
        "gloomily" => "gloomy",
        "nicely" => "nice",
        "progressively" => "progressive",
        "genuinely" => "genuine",
        "characteristically" | "uncharacteristically" => {
            if adverb == "characteristically" {
                "characteristic"
            } else {
                "uncharacteristic"
            }
        }
        "deeply" => "deep",
        "spiritually" => "spiritual",
        "purely" => "pure",
        "satisfyingly" => "satisfying",
        "indolently" => "indolent",
        "obliquely" => "oblique",
        "preferably" => "preferable",
        "oddly" => "odd",
        "professionally" => "professional",
        "indispensably" => "indispensable",
        "dispensably" => "dispensable",
        "consistently" => "consistent",
        "truly" => "true",
        "commonly" => "common",
        "safely" => "safe",
        "evolutionarily" => "evolutionary",
        "internally" => "internal",
        "magically" => "magical",
        "annually" => "annual",
        "brightly" => "bright",
        "officially" => "official",
        "inofficially" => "inofficial",
        "perfectly" => "perfect",
        "overly" => "over",
        "tropically" => "tropical",
        "brilliantly" => "brilliant",
        "exclusively" => "exclusive",
        "commercially" => "commercial",
        "mischievously" => "mischievous",
        "weirdly" => "weird",
        "routinely" => "routine",
        "gruffly" => "gruff",
        "naturally" => "natural",
        "lightly" => "light",
        "haphazardly" => "haphazard",
        "lovingly" => "loving",
        "sagely" => "sage",
        "systematically" => "systematical",
        "academically" => "academical",
        "jokingly" => "joking",
        "primarily" => "primary",
        "secondarily" => "secondary",
        "peacefully" => "peaceful",
        "thankfully" => "thankful",
        "reliably" => "reliable",
        "unreliably" => "unreliable",
        "infinitesimally" => "infinitesimal",
        "hugely" => "huge",
        "strictly" => "strict",
        "morally" => "moral",
        "involuntarily" => "involuntary",
        "voluntarily" => "voluntary",
        "vanishingly" => "vanishing",
        "typically" => "typical",
        "playfully" => "playful",
        "wonderfully" => "wonderful",
        "roguishly" => "roguish",
        "emotionally" => "emotional",
        "efficiently" => "efficient",
        "unkindly" => "unkind",
        "mentally" => "mental",
        "credibly" => "credible",
        "seductively" => "seductive",
        "rashly" => "rash",
        "periodically" => "periodical",
        "comparatively" => "comparative",
        "confidentially" => "confidential",
        "dominantly" => "dominant",
        "forcibly" => "forcible",
        "formerly" => "former",
        "financially" => "financial",
        "urgently" => "urgent",
        "inherently" => "inherent",
        "historically" => "historical",
        "tightly" => "tight",
        "greedily" => "greedy",
        "fluently" => "fluent",
        "ordinarily" => "ordinary",
        "inevitably" => "inevitable",
        "liquidly" => "liquid",
        "supremely" => "supreme",
        "initially" => "initial",
        "unjustly" => "unjust",
        "justly" => "just",
        "plausibly" => "plausible",
        "amiably" => "amiable",
        "massively" => "massive",
        "lowly" => "low",
        "notoriously" => "notorious",
        "meaningfully" => "meaningful",
        "approximately" => "approximate",
        "extraordinarily" => "extraordinary",
        "warmly" => "warm",
        "nearly" => "near",
        "strategically" => "strategical",
        "endlessly" => "endless",
        "virtually" => "virtual",
        "regularly" => "regular",
        "deliberately" => "deliberate",
        "reasonably" => "reasonable",
        "similarly" => "similar",
        "flexibly" => "flexible",
        "softly" => "soft",
        "responsibly" => "responsible",
        "irresponsibly" => "irresponsible",
        "sweetly" => "sweet",
        "comfortably" => "comfortable",
        "uncomfortably" => "uncomfortable",
        "intricately" => "intricate",
        "unnecessarily" => "unnecessary",
        "obstinately" => "obstinate",
        "reportedly" => "reported",
        "loosely" => "loose",
        "profusely" => "profuse",
        "mortally" => "mortal",
        "dynamically" => "dynamical",
        "illegally" => "illegal",
        "legally" => "legal",
        "undoubtedly" => "undoubted",
        "humanly" => "human",
        "likewise" => "similar",
        "intrinsically" => "intrinsic",
        "substantially" => "substantial",
        "suspiciously" => "suspicious",
        "generationally" => "generational",
        "loudly" => "loud",
        "moderately" => "moderate",
        "gravely" => "grave",
        "temporally" => "temporal",
        "digitally" => "digital",
        "finely" => "fine",
        "respectfully" => "respectful",
        "questioningly" => "questioning",
        "diagonally" => "diagonal",
        "additionally" => "additional",
        "sexually" => "sexual",
        "remarkably" => "remarkable",
        "acutely" => "acute",
        "linearly" => "linear",
        "perfunctorily" => "perfunctory",
        "unbelievably" => "unbelievable",
        "merrily" => "merry",
        "beneath" => "below",
        "lest" => "least",
        "either" => "other",
        "nasally" => "nasal",
        "concretely" => "concrete",
        "intuitively" => "intuitive",
        "please" => "pleasing",
        "intermediately" => "intermediate",
        "powerfully" => "powerful",
        "fairly" => "fair",
        "wholly" => "whole",
        "keenly" => "keen",
        "unconsciously" => "unconscious",
        "consciously" => "conscious",
        "humanely" => "humane",
        "honorably" => "honorable",
        "rudely" => "rude",
        "incorrectly" => "incorrect",
        "correctly" => "correct",
        "mistakenly" => "mistaken",
        "wrongly" => "wrong",
        "morosely" => "morose",
        "worryingly" => "worrying",
        "drastically" => "drastical",
        "willingly" => "willing",
        "additively" => "additive",
        "drolly" => "droll",
        "statically" => "statical",
        "hopefully" => "hopeful",
        "untruthfully" => "untruthful",
        "truthfully" => "truthful",
        "attractively" => "attractive",
        "supposedly" => "supposed",
        "overwhelmingly" => "overwhelming",
        "imperfectly" => "imperfect",
        "deftly" => "deft",
        "wildly" => "wild",
        "sheepishly" => "sheepish",
        "hotly" => "hot",
        "genetically" => "genetic",
        "inexplicably" => "inexplicable",
        "explicably" => "explicable",
        "domestically" => "domestical",
        "invisibly" => "invisible",
        "visibly" => "visible",
        "noteworthily" => "noteworthy",
        "unexpectably" => "unexpectable",
        "expectably" => "expectable",
        "foreseeably" => "foreseeable",
        "unforeseeably" => "unforeseeable",
        "distinctly" => "distinct",
        "unequivocally" => "unequivocal",
        "signally" => "signal",
        "medically" => "medical",
        "certainly" => "certain",
        "beautifully" => "beautiful",
        "firmly" => "firm",
        "electrically" => "electrical",
        "gradually" => "gradual",
        "grossly" => "gross",
        "memorably" => "memorable",
        "unmemorably" => "unmemorable",
        "shelly" => "shell",
        "strangely" => "strange",
        "unhealthily" => "unhealthy",
        "healthily" => "healthy",
        "harshly" => "harsh",
        "proudly" => "proud",
        "lately" => "late",
        "remotely" => "remote",
        "longly" => "long",
        "politely" => "polite",
        "ethically" => "ethical",
        "noticeably" => "noticeable",
        "unnoticeably" => "unnoticeable",
        "consequently" => "consequent",
        "snugly" => "snug",
        "mainly" => "main",
        "popularly" => "popular",
        "improperly" => "improper",
        "deliverly" => "delivery",
        "rushingly" => "rushing",
        "gravitationally" => "gravitational",
        "cruelly" => "cruel",
        "optimally" => "optimal",
        "fictionally" => "fictional",
        "manageably" => "manageable",
        "unmanageably" => "unmanageable",
        "fashionably" => "fashionable",
        "secondly" => "second",
        "thirdly" => "third",
        "curtly" => "curt",
        "secretively" => "secretive",
        "surprisingly" => "surprising",
        "sociologically" => "sociological",
        "severely" => "severe",
        "ruffianly" => "ruffian",
        "bigly" => "big",
        "frequently" => "frequent",
        "irrationally" => "irrational",
        "rationally" => "rational",
        "riotously" => "riotous",
        "excruciatingly" => "excruciating",
        "intensively" => "intensive",
        "separately" => "separate",
        "favorably" => "favorable",
        "favourably" => "favourable",
        "unfavorably" => "unfavorable",
        "unfavourably" => "unfavourable",
        "fittingly" => "fitting",
        "orally" => "oral",
        "jointly" => "joint",
        "methodically" => "methodical",
        "ecologically" => "ecological",
        "irrepressibly" => "irrepressible",
        "repressibly" => "repressible",
        "heartily" => "hearty",
        "smoothly" => "smooth",
        "dreamily" => "dreamy",
        "indirectly" => "indirect",
        "fascinatingly" => "fascinating",
        "scientifically" => "scientific",
        "unhappily" => "unhappy",
        "publicly" => "public",
        "healthfully" => "healthful",
        "genially" => "genial",
        "ineludibly" => "ineludible",
        "tenderly" => "tender",
        "arguably" => "arguable",
        "comparably" => "comparable",
        "procedurally" => "procedural",
        "interchangeably" => "interchangeable",
        "conceivably" => "conceivable",
        "resignedly" => "resigned",
        "vehemently" => "vehement",
        "horribly" => "horrible",
        "teasingly" => "teasing",
        "figuratively" => "figurative",
        "excitingly" => "exciting",
        "haltingly" => "halting",
        "phonetically" => "phonetic",
        "proverbially" => "proverbial",
        "informally" => "informal",
        "cozily" => "cozy",
        "cosily" => "cosy",
        "constantly" => "constant",
        "rightfully" => "rightful",
        "reluctantly" => "reluctant",
        "externally" => "external",
        "intellectually" => "intellectual",
        "dramatically" => "dramatic",
        "freshly" => "fresh",
        "casually" => "casual",
        "unevenly" => "uneven",
        "enormously" => "enormous",
        "callously" => "callous",
        "imperiously" => "imperious",
        "messily" => "messy",
        "alternatively" => "alternative",
        "gladly" => "glad",
        "adversely" => "adverse",
        "petulantly" => "petulant",
        "shakily" => "shaky",
        "menacingly" => "menacing",
        "consensually" => "consensual",
        "bitterly" => "bitter",
        "terminally" => "terminal",
        "faintly" => "faint",
        "brusquely" => "brusque",
        "humbly" => "humble",
        "promptly" => "prompt",
        "identically" => "identical",
        "militarily" => "military",
        "neatly" => "neat",
        "insanely" => "insane",
        "analytically" => "analytical",
        "firstly" => "first",
        "twice" => "second",
        _ => return None,
    })
}

fn adverb_per(adverb: &str) -> &'static str {
    match adverb {
        "fast" => "fast",
        "hard" => "hard",
        "late" => "late",
        "early" => "early",
        "daily" => "daily",
        "straight" => "straight",
        _ => "",
    }
}

fn adverb_filter_en(ctx: &mut FilterCtx, replacements: Vec<String>) -> Option<JavaOutcome> {
    let adverb = ctx.arg("adverb")?;
    let noun = ctx.arg("noun")?;
    if let Some(adjective) = adverb2adj(&adverb) {
        if adjective != adverb {
            return keep(ctx, vec![format!("{} {}", adjective, noun)]);
        }
    }
    // no mapping: the original suggestion is kept untouched
    keep(ctx, replacements)
}
