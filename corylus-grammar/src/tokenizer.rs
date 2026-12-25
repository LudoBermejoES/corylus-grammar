//! A tokenizer to split raw text into tokens.
//! Tokens are assigned lemmas and part-of-speech tags by lookup from a [Tagger][tag::Tagger] and chunks containing
//! information about noun / verb and grammatical case by a statistical [Chunker][chunk::Chunker].
//! Tokens are *disambiguated* (i. e. information from the initial assignment is changed) in a rule-based way by
//! [DisambiguationRule][crate::rule::DisambiguationRule]s.

use crate::{
    rule::id::{Index, Selector},
    rule::MatchSentence,
    types::*,
    utils::{
        clock::{Clock, ENDLESS},
        parallelism::MaybeParallelIterator,
        regex::Regex,
    },
    Error,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    ops::Range,
    path::Path,
    sync::Arc,
};

pub mod chunk;
pub mod multiword;
pub mod tag;

use chunk::Chunker;
use multiword::MultiwordTagger;
use tag::Tagger;

use crate::rule::{disambiguation::Disambiguation, DisambiguationRule};

/// Split a text at the points where the given function is true.
/// Keeps the separators. See https://stackoverflow.com/a/40296745.
fn split<F>(text: &str, split_func: F) -> Vec<&str>
where
    F: Fn(char) -> bool,
{
    let mut result = Vec::new();
    let mut last = 0;
    for (index, matched) in text.match_indices(split_func) {
        if last != index {
            result.push(&text[last..index]);
        }
        result.push(matched);
        last = index + matched.len();
    }
    if last < text.len() {
        result.push(&text[last..]);
    }

    result
}

/// Port of LT's `WordTokenizer.joinUrls`. `tokens` are slices of `text` in order.
fn join_urls<'t>(text: &'t str, tokens: &[&'t str]) -> Vec<&'t str> {
    const PROTOCOLS: [&str; 18] = [
        "http", "https", "ws", "wss", "ftp", "ftps", "sftp", "file", "mailto", "tel", "sms", "git",
        "ssh", "data", "magnet", "smb", "slack", "spotify",
    ];
    let start = |i: usize| tokens[i].as_ptr() as usize - text.as_ptr() as usize;
    let end = |i: usize| start(i) + tokens[i].len();
    // the token `n` places after `i`, if there is no space in between
    let after = |i: usize, n: usize| {
        let glued = i + n < tokens.len() && (i..i + n).all(|k| end(k) == start(k + 1));
        if glued { tokens[i + n] } else { "" }
    };
    let is_domain = |w: &str| {
        w.len() > 1
            && !w.starts_with('-')
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let starts_at = |i: usize| {
        let dotted = is_domain(tokens[i]) && after(i, 1) == "." && is_domain(after(i, 2));
        (PROTOCOLS.contains(&tokens[i])
            && (after(i, 1), after(i, 2), after(i, 3)) == (":", "/", "/"))
            || (tokens[i] == "www" && after(i, 1) == ".")
            || (dotted && after(i, 3) == "/")
            || (dotted && after(i, 3) == "." && is_domain(after(i, 4)) && after(i, 5) == "/")
    };
    let is_url_text = |w: &str| {
        w.chars()
            .all(|c| matches!(c, '$'..='_' | 'a'..='z' | '!' | '#' | '~') || "ÄÖÜäöü".contains(c))
    };
    let ends_at = |i: usize, quote: Option<&str>| {
        let token = tokens[i];
        if token == ")" || token == "]" || !is_url_text(token) {
            return true;
        }
        let is_quote = quote == Some(token);
        if end(i) == text.len() {
            return token == "." || is_quote;
        }
        let next = after(i, 1);
        let next_ends =
            matches!(next, "" | "\"" | "»" | "«" | "‘" | "’" | "“" | "”" | "'" | ".");
        next_ends && (is_quote || matches!(token, "." | "," | ";" | ":" | "!" | "?"))
    };

    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let first = i;
        if starts_at(i) {
            let quote = if i > 0 && end(i - 1) == start(i) { Some(tokens[i - 1]) } else { None };
            while !after(i, 1).is_empty() && !ends_at(i + 1, quote) {
                i += 1;
            }
            out.push(&text[start(first)..end(i)]);
            // the token that ends an address does not begin another one
            if !after(i, 1).is_empty() {
                i += 1;
                out.push(tokens[i]);
            }
        } else {
            out.push(tokens[i]);
        }
        i += 1;
    }
    out
}

/// "--seco-" -> [-][-][seco][-]
fn split_edge_hyphens(word: &str) -> Vec<&str> {
    let head = word.len() - word.trim_start_matches('-').len();
    let tail = word.trim_end_matches('-').len().max(head);
    let mut parts: Vec<_> = (0..head).map(|i| &word[i..i + 1]).collect();
    if tail > head {
        parts.push(&word[head..tail]);
    }
    parts.extend((tail..word.len()).map(|i| &word[i..i + 1]));
    parts
}

/// Splits `word` keeping every apostrophe as its own token.
fn split_at_apostrophes<'t>(word: &'t str, tokens: &mut Vec<&'t str>) {
    let mut start = 0usize;
    for (i, c) in word.char_indices() {
        if c == '\'' || c == '\u{2019}' {
            if i > start {
                tokens.push(&word[start..i]);
            }
            tokens.push(&word[i..i + c.len_utf8()]);
            start = i + c.len_utf8();
        }
    }
    if start < word.len() {
        tokens.push(&word[start..]);
    }
}

/// Words that end like a contraction and are not one.
fn is_whole_contraction(word: &str) -> bool {
    const WHOLE: [&str; 11] = [
        "fo'c'sle", "rec'd", "rec's", "ok'd", "cc'd", "cc's", "dj'd", "pm'd", "pm's", "md'd",
        "rsvp'd",
    ];

    WHOLE.contains(&word.to_lowercase().replace('\u{2019}', "'").as_str())
}

/// LT EnglishWordTokenizer's contraction patterns: "doesn't" -> [does][n't],
/// "it's" -> [it]['s], "'twas" -> ['t][was]. `None` for any other word.
fn english_contraction(word: &str) -> Option<Vec<&str>> {
    const NEGATED: [&str; 29] = [
        "are", "is", "were", "was", "do", "does", "did", "have", "has", "had", "wo", "would", "ca",
        "could", "sha", "should", "must", "ai", "ought", "might", "need", "may", "am", "dare",
        "das", "dass", "hai", "used", "use",
    ];
    if !word.contains(|c| c == '\'' || c == '\u{2019}') {
        return None;
    }
    let lower = word.to_lowercase().replace('\u{2019}', "'");
    if is_whole_contraction(word) {
        return None;
    }
    // splits `word` before its last `chars` characters
    let cut = |word: &'_ str, chars: usize| {
        word.char_indices()
            .rev()
            .nth(chars - 1)
            .map_or(0, |(i, _)| i)
    };

    if let Some(stem) = lower.strip_suffix("n't") {
        if NEGATED.contains(&stem.trim_start_matches('\'')) {
            let (head, tail) = word.split_at(cut(word, 3));
            return Some(vec![head, tail]);
        }
    }
    for was in &["was", "were", "is"] {
        if lower.strip_prefix("'t") == Some(was) {
            let (head, tail) = word.split_at(cut(word, was.len()));
            return Some(vec![head, tail]);
        }
    }
    let trail = if lower.ends_with('\'') || lower.ends_with('-') {
        1
    } else {
        0
    };
    let stem = &lower[..lower.len() - trail];
    let suffix = ["'m", "'re", "'ll", "'ve", "'d", "'s"]
        .iter()
        .find(|s| stem.len() > s.len() && stem.ends_with(*s))?;
    let (body, end) = if trail == 0 {
        (word, "")
    } else {
        word.split_at(cut(word, trail))
    };
    let (head, tail) = body.split_at(cut(body, suffix.len()));
    Some([head, tail, end].iter().copied().filter(|x| !x.is_empty()).collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TokenizerLangOptions {
    /// Whether to allow errors while constructing the tokenizer.
    pub allow_errors: bool,
    /// Disambiguation Rule selectors to use in this tokenizer.
    #[serde(default)]
    pub ids: Vec<Selector>,
    /// Disambiguation Rule selectors to ignore in this tokenizer.
    #[serde(default)]
    pub ignore_ids: Vec<Selector>,
    /// Specific examples in the notation `{id}:{example_index}` which are known to fail.
    #[serde(default)]
    pub known_failures: Vec<String>,
    /// The characters of a word besides letters and digits, for languages whose LT
    /// tokenizer splits at any other character. `None`: split at a fixed list.
    #[serde(default)]
    pub word_chars: Option<String>,
    /// Extra language-specific characters to split text on.
    #[serde(default)]
    pub extra_split_chars: Vec<char>,
    /// Extra language-specific Regexes of which the matches will *not* be split into multiple tokens.
    #[serde(default)]
    pub extra_join_regexes: Vec<Regex>,
    /// Whether to keep addresses in one token as LT's `WordTokenizer` does.
    #[serde(default)]
    pub join_urls: bool,
    /// LT's English tokenizer splits a leading or trailing hyphen off an
    /// unknown whitespace chunk ("seco- ndary" -> [seco][-][ndary]), while
    /// intra-word hyphens stay part of the token ("well-suiting").
    #[serde(default)]
    pub split_edge_hyphens: bool,
    /// LT's English tokenizer on an unknown chunk containing an apostrophe:
    /// if the part before the first apostrophe is a known word, the
    /// apostrophe is glued to the remainder ("We'RE" -> [We]['RE]);
    /// otherwise the chunk splits into [left][apos][right]
    /// ("didnt't" -> [didnt]['][t]).
    #[serde(default)]
    pub apostrophe_glue_after_known: bool,
}

impl Default for TokenizerLangOptions {
    fn default() -> Self {
        TokenizerLangOptions {
            allow_errors: false,
            ids: Vec::new(),
            ignore_ids: Vec::new(),
            known_failures: Vec::new(),
            word_chars: None,
            extra_split_chars: Vec::new(),
            extra_join_regexes: Vec::new(),
            join_urls: false,
            split_edge_hyphens: false,
            apostrophe_glue_after_known: false,
        }
    }
}

/// An iterator over [IncompleteSentence]s. Has the same properties as [SentenceIter].
pub struct IncompleteSentenceIter<'t> {
    text: &'t str,
    splits: Vec<Range<usize>>,
    tokenizer: &'t Tokenizer,
    index: usize,
    position: Position,
    clock: &'t Clock,
}

impl<'t> Iterator for IncompleteSentenceIter<'t> {
    type Item = IncompleteSentence<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index == self.splits.len() {
            return None;
        }

        let mut range = self.splits[self.index].clone();
        self.index += 1;

        // as long as the current sentence contains only whitespace, add the next sentence
        // in practice, this might never happen, but we can not make any assumption about
        // SRX rule behavior here.
        while self.text[range.clone()].trim().is_empty() && self.index < self.splits.len() {
            range.end = self.splits[self.index].end;
            self.index += 1;
        }

        let sentence = self
            .tokenizer
            .tokenize_until(&self.text[range.clone()], self.clock)
            .map(|x| x.rshift(self.position));

        self.position += Position {
            char: self.text[range.clone()].chars().count(),
            byte: range.len(),
        };

        sentence
    }
}

/// An iterator over [Sentence]s. Has some key properties:
/// - Preceding whitespace is always included so the first sentence always starts at byte and char index zero.
/// - There are no gaps between sentences i.e. `sentence[i - 1].span().end() == sentence[i].span().start()`.
/// - Behavior for trailing whitespace is not defined. Can be included in the last sentence or not be part of any sentence.
pub struct SentenceIter<'t> {
    inner: IncompleteSentenceIter<'t>,
    tokenizer: &'t Tokenizer,
}

impl<'t> Iterator for SentenceIter<'t> {
    type Item = Sentence<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner
            .next()
            .map(|sentence| self.tokenizer.disambiguate(sentence).into_sentence())
    }
}

/// The complete Tokenizer doing tagging, chunking and disambiguation.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Tokenizer {
    pub(crate) rules: Vec<DisambiguationRule>,
    pub(crate) chunker: Option<Chunker>,
    pub(crate) sentencizer: crate::segment::Rules,
    pub(crate) multiword_tagger: Option<MultiwordTagger>,
    pub(crate) tagger: Arc<Tagger>,
    pub(crate) lang_options: TokenizerLangOptions,
}

impl Tokenizer {
    /// Creates a new tokenizer from a path to a binary.
    ///
    /// The file stays mapped while the value lives: replace it by renaming a new one over
    /// it, because truncating it in place can kill the process.
    ///
    /// # Errors
    /// - If the file can not be opened.
    /// - If the file content can not be deserialized to a rules set.
    pub fn new<P: AsRef<Path>>(p: P) -> Result<Self, Error> {
        crate::utils::load::from_path(p.as_ref())
    }

    /// Creates a new tokenizer from a path to a binary and sets its language.
    pub fn with_lang<P: AsRef<Path>>(p: P, lang: &str) -> Result<Self, Error> {
        let mut tokenizer = Self::new(p)?;
        tokenizer.set_lang(lang);
        Ok(tokenizer)
    }

    /// Turns on how LanguageTool splits words in this language, which the binary does not keep.
    pub fn set_lang(&mut self, lang: &str) {
        match lang {
            "en" | "en-US" | "en-GB" => self.set_english_apostrophes(true),
            _ => {}
        }
    }

    /// Creates a new tokenizer from a reader.
    pub fn from_reader<R: Read>(reader: R) -> Result<Self, Error> {
        crate::utils::load::from_reader(reader)
    }

    /// Enable LT EnglishTokenizer apostrophe/edge-hyphen behavior: glue the
    /// apostrophe to a known or uppercase remainder ("We'Re" -> [We]['Re])
    /// and split unknown chunks at every apostrophe (each ' its own token).
    /// Without this, "We'Re" stays one token and LT's APOS_RE rulegroup can
    /// never fire (probed live: LT fires APOS_RE, port returns nothing).
    pub fn set_english_apostrophes(&mut self, enabled: bool) {
        self.lang_options.apostrophe_glue_after_known = enabled;
        self.lang_options.split_edge_hyphens = enabled;
    }

    /// Serializes this rules set to a writer.
    pub fn to_writer<W: Write>(&self, writer: W) -> Result<(), Error> {
        Ok(bincode::serialize_into(writer, &self)?)
    }

    /// Gets all disambigation rules in the order they are applied.
    pub fn rules(&self) -> &[DisambiguationRule] {
        &self.rules
    }

    /// Gets the lexical tagger.
    pub fn tagger(&self) -> &Arc<Tagger> {
        &self.tagger
    }

    /// Gets the chunker if one exists.
    pub fn chunker(&self) -> &Option<Chunker> {
        &self.chunker
    }

    pub(crate) fn lang_options(&self) -> &TokenizerLangOptions {
        &self.lang_options
    }

    pub(crate) fn disambiguate_up_to_id<'t>(
        &'t self,
        sentence: IncompleteSentence<'t>,
        id: Option<&Index>,
    ) -> IncompleteSentence<'t> {
        self.disambiguate_until(sentence, id, &ENDLESS)
    }

    /// Incomplete when `clock` runs out.
    fn disambiguate_until<'t>(
        &'t self,
        mut sentence: IncompleteSentence<'t>,
        id: Option<&Index>,
        clock: &Clock,
    ) -> IncompleteSentence<'t> {
        let n = id.map_or(self.rules.len(), |id| {
            self.rules.iter().position(|x| x.id == *id).unwrap()
        });
        let mut i = 0;

        while i < n && !clock.over() {
            let complete_sentence = sentence.clone().into_sentence();
            let match_sentence = MatchSentence::with_clock(&complete_sentence, clock);

            let result = self.rules[i..n]
                .iter()
                .enumerate()
                .filter_map(|(j, rule)| {
                    if clock.over() {
                        return None;
                    }
                    let changes = rule.apply(&match_sentence);
                    if changes.is_empty() {
                        None
                    } else {
                        Some((j + i, changes))
                    }
                })
                .next();

            if let Some((index, changes)) = result {
                let before = sentence.clone();
                self.rules[index].change(&mut sentence, changes, clock);
                // LT adds readings in place, so an added one can lead to the next match
                // of the same rule ("33 1 42")
                let is_done = !matches!(self.rules[index].disambiguations, Disambiguation::Add(_))
                    || before == sentence;
                i = index + usize::from(is_done);
            } else {
                i = n;
            }
        }

        sentence
    }

    /// Apply rule-based disambiguation to the tokens.
    /// This does not change the number of tokens, but can change the content arbitrarily.
    pub fn disambiguate<'t>(&'t self, sentence: IncompleteSentence<'t>) -> IncompleteSentence<'t> {
        self.disambiguate_up_to_id(sentence, None)
    }

    fn get_token_ranges<'t>(
        &self,
        text: &'t str,
        clock: &Clock,
    ) -> impl ExactSizeIterator<Item = Range<usize>> + 't {
        let mut tokens = Vec::new();

        let glue_mode = self.lang_options.apostrophe_glue_after_known;
        let split_char = |c: char| {
            if let Some(word_chars) = &self.lang_options.word_chars {
                return !(c.is_alphabetic()
                    || c.is_ascii_digit()
                    || matches!(c as u32, 0x300..=0x36F)
                    || word_chars.contains(c)
                    || (glue_mode && (c == '\'' || c == '\u{2019}')));
            }
            c.is_whitespace()
                || (crate::utils::splitting_chars().contains(c)
                    && !(glue_mode && (c == '\'' || c == '\u{2019}')))
                // emoji and pictographic symbols are token boundaries in
                // LT ("\u{1f44d}fine\u{1f44d}" tokenizes as three tokens;
                // the speller then checks "fine" alone)
                || matches!(c as u32,
                    0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF
                    | 0xFE0F | 0x2190..=0x21FF | 0x1F1E6..=0x1F1FF)
        };
        // English writes the apostrophe as ' or ’ and the dictionary only has '
        let known = |word: &str| {
            self.tagger.id_word(word.into()).1.is_some()
                || (glue_mode
                    && word.contains('\u{2019}')
                    && self.tagger.id_word(word.replace('\u{2019}', "'").into()).1.is_some())
                // LT's tagger also looks up "Ma'am" and "MA'AM" in lowercase
                || (glue_mode
                    && word.contains(|c| c == '\'' || c == '\u{2019}')
                    && (crate::utils::is_title_case(word) || crate::utils::is_uppercase(word))
                    && self
                        .tagger
                        .id_word(word.to_lowercase().replace('\u{2019}', "'").into())
                        .1
                        .is_some())
                || (self.tagger.lang_options().spanish_fallbacks
                    && word.contains('-')
                    && !self.tagger.spanish_extra_tags(word).is_empty())
        };
        let split_text = |text: &'t str| {
            let mut tokens = Vec::new();
            let edge_hyphens = self.lang_options.split_edge_hyphens;
            for pretoken in split(text, split_char)
                .into_iter()
                .flat_map(|x| if edge_hyphens { split_edge_hyphens(x) } else { vec![x] })
                .enumerate()
                .take_while(|(i, _)| !clock.over_at(*i))
                .map(|(_, pretoken)| pretoken)
            {
                // contractions come apart even when the dictionary has them whole
                if let Some(parts) = glue_mode.then(|| english_contraction(pretoken)).flatten() {
                    for part in parts {
                        self.push_apostrophe_part(part, &mut tokens);
                    }
                } else if known(pretoken)
                    // LT's tagger reads a dropped g ("sayin'") as the -ing form
                    || (glue_mode
                        && pretoken
                            .strip_suffix('\'')
                            .or_else(|| pretoken.strip_suffix('\u{2019}'))
                            .filter(|stem| stem.ends_with("in"))
                            .map_or(false, |stem| known(&format!("{}g", stem.to_lowercase()))))
                {
                    tokens.push(pretoken);
                } else if self.lang_options.apostrophe_glue_after_known
                    && pretoken.chars().any(|c| c == '\'' || c == '\u{2019}')
                {
                    // LT EnglishWordTokenizer: only a contraction suffix stays with
                    // its apostrophe ("It's"); any other unknown word splits at
                    // each one ("We'are" -> We ' are)
                    let suffix = pretoken.rfind(|c| c == '\'' || c == '\u{2019}').filter(|&i| {
                        let rest = pretoken[i..].chars().skip(1).collect::<String>().to_lowercase();
                        i > 0
                            && !is_whole_contraction(pretoken)
                            && matches!(rest.as_str(), "m" | "re" | "ll" | "ve" | "d" | "s")
                    });
                    match suffix {
                        Some(i) => {
                            self.push_apostrophe_part(&pretoken[..i], &mut tokens);
                            self.push_apostrophe_part(&pretoken[i..], &mut tokens);
                        }
                        None => split_at_apostrophes(pretoken, &mut tokens),
                    }
                } else {
                    // otherwise, potentially split it again with `extra_split_chars` e. g. "-"
                    tokens.extend(split(pretoken, |c| {
                        split_char(c) || self.lang_options.extra_split_chars.contains(&c)
                    }));
                }
            }

            // LT's km tokenizer emits \u200b as its own token, but LT pattern
            // matching runs over getTokensWithoutWhitespace which drops it —
            // ZWSP is a word boundary, not a word. Drop ZWSP-only tokens so
            // patterns match across the boundary while the preceding char
            // stays non-whitespace ("no space before" semantics preserved).
            tokens.retain(|t| !t.chars().all(|c| c == '\u{200b}'));

            tokens
        };

        let mut joined_mask = vec![false; text.len()];
        let mut joins = Vec::new();

        for regex in self.lang_options.extra_join_regexes.iter() {
            for captures in regex.captures_iter_until(text, clock.deadline) {
                let mat = match captures.get(0) {
                    Some(mat) => mat,
                    None => continue,
                };
                if !joined_mask[mat.start()..mat.end()].iter().any(|x| *x) {
                    joins.push(mat.start()..mat.end());
                    joined_mask[mat.start()..mat.end()]
                        .iter_mut()
                        .for_each(|x| *x = true);
                }
            }
        }

        joins.sort_by(|a, b| a.start.cmp(&b.start));

        let mut prev = 0;
        for range in joins {
            tokens.extend(split_text(&text[prev..range.start]));
            prev = range.end;
            tokens.push(&text[range]);
        }

        tokens.extend(split_text(&text[prev..text.len()]));
        if self.lang_options.join_urls {
            tokens = join_urls(text, &tokens);
        }
        tokens.into_iter().map(move |token| {
            let byte_start = (token.as_ptr() as usize)
                .checked_sub(text.as_ptr() as usize)
                .expect("Each token str is a slice of the text str.");

            byte_start..byte_start + token.len()
        })
    }

    /// Tokenize the given sentence. This applies chunking and tagging, but does not do disambiguation.
    // NB: this is not public because it could be easily misused by passing a text instead of one sentence.
    /// LT `wordsToAdd`: a piece the tagger does not know splits at its apostrophes
    /// ("'Ve" -> ' Ve).
    fn push_apostrophe_part<'t>(&self, part: &'t str, tokens: &mut Vec<&'t str>) {
        let typewriter = part.replace('\u{2019}', "'");
        let known = |w: &str| self.tagger.id_word(w.into()).1.is_some();
        // like LT's tagger, an all-caps part ("'S") is looked up in lowercase, a mixed one is not
        if known(part)
            || known(&typewriter)
            || (!typewriter.chars().any(char::is_lowercase) && known(&typewriter.to_lowercase()))
        {
            tokens.push(part);
        } else {
            split_at_apostrophes(part, tokens);
        }
    }

    pub(crate) fn tokenize<'t>(&'t self, sentence: &'t str) -> Option<IncompleteSentence<'t>> {
        self.tokenize_until(sentence, &ENDLESS)
    }

    /// Incomplete, or `None`, when `clock` runs out.
    fn tokenize_until<'t>(
        &'t self,
        sentence: &'t str,
        clock: &Clock,
    ) -> Option<IncompleteSentence<'t>> {
        if sentence.trim().is_empty() || clock.over() {
            return None;
        }

        let token_strs: Vec<_> = self
            .get_token_ranges(sentence, clock)
            .filter(|range| !sentence[range.clone()].trim().is_empty())
            .collect();
        let n_token_strs = token_strs.len();

        // bytes and characters before the current token
        let mut counted = (0, 0);
        let mut tokens: Vec<_> = token_strs
            .into_iter()
            .enumerate()
            .take_while(|(i, _)| !clock.over_at(*i))
            .map(|(i, range)| {
                let byte_start = range.start;
                counted.1 += sentence[counted.0..byte_start].chars().count();
                counted.0 = byte_start;
                let char_start = counted.1;

                let token_text = sentence[range].trim();

                let is_sentence_start = i == 0;
                // LT JLanguageTool.analyzeText: `tokenArray[lastToken].setSentEnd()`
                // — UNCONDITIONAL on the last non-whitespace token, punctuated
                // or not (only trailing whitespace is skipped)
                let is_sentence_end = i == n_token_strs - 1;

                // LT reads an English ’ as ': the word is matched and tagged that way,
                // the span still points at the text as written
                let typed = (self.lang_options.apostrophe_glue_after_known
                    && token_text.contains('\u{2019}')
                    && token_text.chars().any(char::is_alphabetic))
                .then(|| token_text.replace('\u{2019}', "'"));
                let add_lower = if is_sentence_start { Some(true) } else { None };

                let mut tags: Vec<_> = match &typed {
                    Some(word) => self
                        .tagger
                        .get_tags_with_options(word, add_lower, None)
                        // the lemmas may borrow from `word`, which ends here
                        .map(|data| {
                            let lemma = data.lemma().as_str().to_string();
                            let pos = data.pos().as_str().to_string();
                            WordData::new(
                                self.tagger.id_word(lemma.into()),
                                self.tagger.id_tag_stored(&pos),
                            )
                        })
                        .collect(),
                    None => self
                        .tagger
                        .get_tags_with_options(token_text, add_lower, None)
                        .collect(),
                };

                if self.tagger.lang_options().spanish_fallbacks {
                    for (lemma, pos) in self.tagger.spanish_extra_tags(token_text) {
                        tags.push(WordData::new(
                            self.tagger.id_word(lemma.into()),
                            self.tagger.id_tag_stored(&pos),
                        ));
                    }
                }

                IncompleteToken::new(
                    Word::new(
                        self.tagger
                            .id_word(typed.map_or_else(|| token_text.into(), Into::into)),
                        tags,
                    ),
                    Span::new(
                        byte_start..byte_start + token_text.len(),
                        char_start..char_start + token_text.chars().count(),
                    ),
                    is_sentence_end,
                    sentence[..byte_start].ends_with(char::is_whitespace),
                    Vec::new(),
                )
            })
            .collect();

        let mut sentence = IncompleteSentence::new(tokens, sentence, &self.tagger);

        if clock.over() {
            return Some(sentence);
        }

        if let Some(chunker) = &self.chunker {
            chunker.apply(&mut sentence, clock);
        }

        if let Some(multiword_tagger) = &self.multiword_tagger {
            multiword_tagger.apply(&mut sentence);
        }

        Some(sentence)
    }

    /// Splits the text into sentences and tokenizes each sentence.
    pub fn sentencize<'t>(&'t self, text: &'t str) -> IncompleteSentenceIter<'t> {
        self.sentencize_until(text, &ENDLESS)
    }

    fn sentencize_until<'t>(
        &'t self,
        text: &'t str,
        clock: &'t Clock,
    ) -> IncompleteSentenceIter<'t> {
        IncompleteSentenceIter {
            text,
            splits: self.sentencizer.split_ranges(text, clock),
            tokenizer: &self,
            index: 0,
            position: Position::default(),
            clock,
        }
    }

    /// Like [Tokenizer::pipe], but the sentences end when `clock` runs out: one that was
    /// not finished is left out.
    pub(crate) fn pipe_until<'t>(
        &'t self,
        text: &'t str,
        clock: &'t Clock,
    ) -> impl Iterator<Item = Sentence<'t>> {
        self.sentencize_until(text, clock).map_while(move |sentence| {
            let sentence = self.disambiguate_until(sentence, None, clock);
            (!clock.over()).then(|| sentence.into_sentence())
        })
    }

    /// All the sentences of [Tokenizer::pipe_until], several at a time. When `clock` runs out
    /// some are not finished: the caller asks it before using them.
    pub(crate) fn pipe_all<'t>(&'t self, text: &'t str, clock: &'t Clock) -> Vec<Sentence<'t>> {
        let sentences: Vec<_> = self.sentencize_until(text, clock).collect();
        sentences
            .into_maybe_par_iter()
            .map(|sentence| self.disambiguate_until(sentence, None, clock).into_sentence())
            .collect()
    }

    /// Applies the entire tokenization pipeline including sentencization, tagging, chunking and disambiguation.
    pub fn pipe<'t>(&'t self, text: &'t str) -> SentenceIter<'t> {
        SentenceIter {
            inner: self.sentencize(text),
            tokenizer: &self,
        }
    }
}
