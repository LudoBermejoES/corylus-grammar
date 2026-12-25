//! Sets of grammatical error correction rules.

use crate::types::*;
use crate::utils::clock::{Clock, ENDLESS};
use crate::utils::parallelism::{MaybeParallelIterator, MaybeParallelRefIterator};
use crate::{rule::id::Selector, rule::MatchSentence, rule::Rule, tokenizer::Tokenizer, Error};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    iter::FromIterator,
    path::Path,
    time::Instant,
};

/// Language-dependent options for a rule set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RulesLangOptions {
    /// Whether to allow errors while constructing the rules.
    pub allow_errors: bool,
    /// Grammar Rule selectors to use in this set.
    #[serde(default)]
    pub ids: Vec<Selector>,
    /// Grammar Rule selectors to ignore in this set.
    #[serde(default)]
    pub ignore_ids: Vec<Selector>,
}

impl Default for RulesLangOptions {
    fn default() -> Self {
        RulesLangOptions {
            allow_errors: true,
            ids: Vec::new(),
            ignore_ids: Vec::new(),
        }
    }
}

/// An English spelling convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Variant {
    American,
    British,
}

/// The matches of [Rules::check].
pub struct Checked {
    /// In the order of the sentences.
    pub suggestions: Vec<Suggestion>,
    /// Whether every rule ran before the time limit.
    pub complete: bool,
}

/// Which rules on the variants of English run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Variants {
    /// The ones LanguageTool runs for en-US, without the spelling variants, which are part of
    /// its speller.
    LanguageTool,
    /// None: both are right.
    Both,
    One(Variant),
}

impl Variants {
    /// Whether the rules that expect American English run.
    pub(crate) fn american(self) -> bool {
        matches!(self, Variants::LanguageTool | Variants::One(Variant::American))
    }
}

/// How one check runs.
#[derive(Clone, Copy)]
struct Run<'a> {
    /// Runs a single rule id, enabled or not, and keeps overlapping matches.
    only: Option<&'a str>,
    variants: Variants,
    clock: &'a Clock,
}

impl Run<'_> {
    const DEFAULT: Run<'static> =
        Run { only: None, variants: Variants::LanguageTool, clock: &ENDLESS };
}

/// A set of grammatical error correction rules.
#[derive(Serialize, Deserialize, Default)]
pub struct Rules {
    /// Shared auxiliary data for the ported Java rule filters.
    pub(crate) filter_data: crate::rule::filter_data::FilterData,
    pub(crate) rules: Vec<Rule>,
    /// Language code of this rule set, used by the built-in Java-only rules
    /// (e.g. `UPPERCASE_SENTENCE_START`). Not serialized: set it with
    /// [Rules::with_lang] (built-ins degrade to language-independent
    /// behavior when unset).
    #[serde(skip)]
    pub(crate) builtin_lang: Option<String>,
    /// Shared morphological synthesizer used by rules to inflect lemmas in suggestions.
    pub(crate) synth: Option<std::sync::Arc<crate::rule::synthesizer::Synthesizer>>,
    /// Rule-level `<regexp>` rules (regex-on-sentence-text), applied per
    /// sentence like the pattern rules.
    #[serde(default)]
    pub(crate) regex_rules: Vec<crate::rule::regex_rule::RegexRuleDef>,
    /// Parallel to `rules`: whether the rule expects American English. Filled by
    /// [Rules::set_lang].
    #[serde(skip)]
    pub(crate) american: Vec<bool>,
}

/// Port of LT's `SameRuleGroupFilter`, which runs before the overlap filter: of the
/// overlapping (or touching) matches of one rule group, only the first stays.
fn filter_same_group(suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    // "CATEGORY/GROUP/N" -> "CATEGORY/GROUP"; built-ins have a bare id
    let group = |s: &Suggestion| s.source().rsplitn(2, '/').last().map(str::to_string);
    let mut out = Vec::new();
    let mut iter = suggestions.into_iter().peekable();

    while let Some(first) = iter.next() {
        while iter.peek().map_or(false, |next| {
            next.span().char().start <= first.span().char().end
                && first.span().char().start <= next.span().char().end
                && group(next) == group(&first)
        }) {
            iter.next();
        }
        out.push(first);
    }

    out
}

/// Port of `CleanOverlappingFilter.filter` (LT 6.5). Priorities are all
/// treated as equal (no language overrides priority in the languages we
/// build; the `picky` tag only matters at picky level).
fn clean_overlapping(suggestions: Vec<Suggestion>, lang: Option<&str>) -> Vec<Suggestion> {
    let mut clean = Vec::new();
    let mut iter = suggestions.into_iter();
    let mut prev = match iter.next() {
        Some(first) => first,
        None => return clean,
    };
    let (mut prev_from, mut prev_to) =
        (prev.span().char().start, prev.span().char().end);

    for rule_match in iter {
        let (cur_from, cur_to) = (
            rule_match.span().char().start,
            rule_match.span().char().end,
        );
        if cur_from < prev_from {
            // cannot happen (the list is sorted); treat as non-overlapping
            clean.push(prev);
            prev = rule_match;
            let span = prev.span().char().clone();
            prev_from = span.start;
            prev_to = span.end;
            continue;
        }

        let mut is_duplicate_suggestion = false;
        if let (Some(suggestion), Some(prev_suggestion)) = (
            rule_match.replacements().first(),
            prev.replacements().first(),
        ) {
            let (pf, pt) = (prev_from, prev_to); let _ = pf;
            if !suggestion.is_empty() && !prev_suggestion.is_empty() {
                // juxtaposed errors adding a comma in the same place
                if cur_from == pt && prev_suggestion.ends_with(',') && suggestion.starts_with(", ") {
                    is_duplicate_suggestion = true;
                }
                // duplicate suggestion for the same position
                if suggestion.find(' ') > Some(0)
                    && prev_suggestion.find(' ') > Some(0)
                    && cur_from == pt + 1
                {
                    let parts: Vec<&str> = suggestion.split(' ').collect();
                    let parts_prev: Vec<&str> = prev_suggestion.split(' ').collect();
                    if parts_prev.len() > 1
                        && parts.len() > 1
                        && parts_prev[1] == parts[0]
                    {
                        is_duplicate_suggestion = true;
                    }
                }
            }
        }

        // no overlap (juxtaposed errors are kept)
        if cur_from >= prev_to && !is_duplicate_suggestion {
            clean.push(prev);
            prev = rule_match;
            let span = prev.span().char().clone();
            prev_from = span.start;
            prev_to = span.end;
            continue;
        }

        // overlapping: CleanOverlappingFilter semantics — language priority
        let priority_of = |sugg: &Suggestion| -> isize {
            crate::rule::priorities::priority_for_id(lang, sugg.source()) as isize
        };
        let mut cur_priority = priority_of(&rule_match);
        let mut prev_priority = priority_of(&prev);
        if cur_priority == prev_priority {
            // take the longest error:
            cur_priority = (cur_to - cur_from) as isize;
            prev_priority = (prev_to - prev_from) as isize;
        }
        if cur_priority == prev_priority {
            cur_priority += 1; // take the last one (LT: keep web UI results)
        }
        if cur_priority > prev_priority {
            prev = rule_match;
            let span = prev.span().char().clone();
            prev_from = span.start;
            prev_to = span.end;
        }
    }
    clean.push(prev);
    clean
}

/// Categories that Corylus can hide: a hidden match must not have removed a visible one.
const HIDEABLE: [&str; 2] = ["CORYLUS_PRONOUNS/", "CORYLUS_REDUNDANCY/"];

/// Keeps one of each set of overlapping matches. Those of a hideable category stay only
/// where they overlap no other rule's, and never decide which of the others stays.
fn clean_all(mut suggestions: Vec<Suggestion>, lang: Option<&str>) -> Vec<Suggestion> {
    let mut hideable = Vec::new();
    for category in HIDEABLE {
        let (found, others): (Vec<_>, Vec<_>) =
            suggestions.into_iter().partition(|s| s.source().starts_with(category));
        hideable.extend(clean_overlapping(filter_same_group(found), lang));
        suggestions = others;
    }
    let mut kept = clean_overlapping(filter_same_group(suggestions), lang);
    hideable.retain(|h| {
        let h = h.span().char();
        kept.iter().all(|k| k.span().char().end <= h.start || h.end <= k.span().char().start)
    });
    if !hideable.is_empty() {
        kept.append(&mut hideable);
        kept.sort_by_key(|s| s.span().char().start);
    }
    kept
}

/// Off in the data, so they give no alert: they find the narrator's comment in a line of dialogue.
const COMMENT: &str = "CORYLUS_DIALOGUE/DIALOGO_INCISO/";

/// Whether a match of the own rules stands in its line, as a pattern sees one sentence. `before`
/// is the text of the sentence before the match.
fn stands_in_the_line(
    source: &str,
    before: &str,
    ctx: &crate::builtins::TextRuleContext,
) -> bool {
    let line = || {
        let mut line = ctx.line.clone();
        line.read(before);
        line
    };
    match source {
        _ if ctx.is_list_item && source.starts_with("CORYLUS_DIALOGUE/DIALOGO_ESPACIO_TRAS_RAYA/") => false,
        // a dash in the middle of the line can be the closing one
        "CORYLUS_DIALOGUE/DIALOGO_ESPACIO_TRAS_RAYA/0" => line().at_start,
        // "La carta —la contestó ayer— seguía": no one speaks
        "CORYLUS_PRONOUNS/PRONOMBRE_LAISMO_LOISMO/3" => {
            line().dialogue || before.contains(&['»', '”', '"'][..])
        }
        // "les" can be "ustedes" in all that is said aloud
        "CORYLUS_PRONOUNS/PRONOMBRE_LEISMO_PLURAL/0" => !line().is_speech(),
        _ => match source.strip_prefix("CORYLUS_DIALOGUE/DIALOGO_VERBO_EN_MAYUSCULA/") {
            Some(sub_rule) => comments_the_speech(sub_rule, &ctx.previous_text, before),
            None => true,
        },
    }
}

/// Whether a verb of speech that starts with a capital after a dash belongs to the speech before
/// it. The pattern does not see a line break, which starts the line of another speaker, nor the
/// sentence before (`previous`), which the last sub-rule needs.
fn comments_the_speech(sub_rule: &str, previous: &str, before: &str) -> bool {
    let text = format!("{}{}", previous, before);
    let text = text.trim_end_matches(&['—', '–', '-'][..]);
    let speech = text.trim_end();
    !text[speech.len()..].contains(&['\n', '\r'][..])
        && (sub_rule == "0" || speech.ends_with(&['?', '!', '…'][..]) || speech.ends_with("..."))
}

impl Rules {
    /// Creates a new rule set from a path to a binary.
    ///
    /// The file stays mapped while the value lives: replace it by renaming a new one over
    /// it, because truncating it in place can kill the process.
    ///
    /// # Errors
    /// - If the file can not be opened.
    /// - If the file content can not be deserialized to a rules set.
    pub fn new<P: AsRef<Path>>(p: P) -> Result<Self, Error> {
        let mut rules: Rules = crate::utils::load::from_path(p.as_ref())?;
        // A/B switch for the unifier element-filter restriction (LT Unifier
        // parity commit): strip at load to measure its effect per language.
        if std::env::var("CORYLUS_GRAMMAR_NO_UNIFIER_FILTER").is_ok() {
            for rule in &mut rules.rules {
                if let Some(u) = &mut rule.unification {
                    u.element_filters = Vec::new();
                }
            }
        }
        Ok(rules)
    }

    /// Creates a new rule set from a path to a binary and sets its language, with the
    /// speller options that `compile` leaves next to it (`<lang>_speller_meta.txt`).
    pub fn with_lang<P: AsRef<Path>>(p: P, lang: &str) -> Result<Self, Error> {
        let options = p.as_ref().with_file_name(format!("{}_speller_meta.txt", lang));
        let mut rules = Self::new(p)?;
        rules.set_lang(lang, &std::fs::read_to_string(options).unwrap_or_default());
        Ok(rules)
    }

    /// Sets the language, which the binary does not keep: the rules ported from Java
    /// and the speller depend on it. `speller_options` is the content of
    /// `<lang>_speller_meta.txt`; without it the speller gives other suggestions.
    pub fn set_lang(&mut self, lang: &str, speller_options: &str) {
        self.builtin_lang = Some(lang.to_string());
        self.american = self
            .rules
            .iter()
            .map(|rule| lang == "en" && crate::text_rules::is_american(&rule.id().to_string()))
            .collect();
        let speller = match self.filter_data.speller.as_mut() {
            Some(speller) => speller,
            None => return,
        };
        speller.eq_pairs.clear();
        speller.rp_pairs.clear();
        for line in speller_options.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts[..] {
                ["diacritics", value] => speller.ignore_diacritics = value == "true",
                ["eq", a, b] => speller.eq_pairs.extend(a.chars().next().zip(b.chars().next())),
                ["rp", a, b] => speller.rp_pairs.push((a.to_string(), b.to_string())),
                _ => {}
            }
        }
    }

    /// Creates a new rules set from a reader.
    pub fn from_reader<R: Read>(reader: R) -> Result<Self, Error> {
        crate::utils::load::from_reader(reader)
    }

    /// Frees the examples of the rules, which checking a text does not use.
    pub fn discard_examples(&mut self) {
        for rule in &mut self.rules {
            rule.examples = Vec::new();
        }
    }

    /// Serializes this rules set to a writer.
    pub fn to_writer<W: Write>(&self, writer: W) -> Result<(), Error> {
        Ok(bincode::serialize_into(writer, &self)?)
    }

    /// All rules ordered by priority.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The shared morphological synthesizer used by rules to inflect lemmas
    /// in suggestions, if this language has a synthesis dictionary.
    pub fn synthesizer(&self) -> Option<&std::sync::Arc<crate::rule::synthesizer::Synthesizer>> {
        self.synth.as_ref()
    }

    /// The shared filter data (speller, multitoken tables, ...) if any.
    pub fn filter_data(&self) -> &crate::rule::filter_data::FilterData {
        &self.filter_data
    }

    /// All rules ordered by priority (mutable).
    pub fn rules_mut(&mut self) -> &mut [Rule] {
        &mut self.rules
    }

    /// Returns an iterator over all rules matching the selector.
    pub fn select<'a>(&'a self, selector: &'a Selector) -> RulesIter<'a> {
        RulesIter {
            inner: self.rules.iter(),
            selector: Some(selector),
        }
    }

    /// Returns an iterator over all rules matching the selector (mutable).
    pub fn select_mut<'a>(&'a mut self, selector: &'a Selector) -> RulesIterMut<'a> {
        RulesIterMut {
            inner: self.rules.iter_mut(),
            selector: Some(selector),
        }
    }

    /// Enable or disable every rule whose id (e.g. `CATEGORY/GROUP/N` or
    /// `CATEGORY/RULE_ID`) matches the selector — pattern rules and
    /// rule-level `<regexp>` rules. Used to activate `default="off"`
    /// rules on demand (task-3 probe: an explicit activation must fire a
    /// rule that stays silent by default).
    pub fn set_enabled_matching(&mut self, selector: &Selector, enabled: bool) -> usize {
        let mut n = 0;
        for rule in self.rules.iter_mut() {
            if selector.is_match(rule.id()) {
                rule.enabled = enabled;
                n += 1;
            }
        }
        for rule in self.regex_rules.iter_mut() {
            // sources look like `CATEGORY/GROUP/N`; parse manually into an
            // Index (id.rs has no FromStr for it)
            let parts: Vec<&str> = rule.source.split('/').collect();
            if parts.len() == 3 {
                if let Ok(index) = parts[2].parse::<usize>() {
                    let idx = crate::rule::id::Category::new(parts[0])
                        .join(parts[1])
                        .join(index);
                    if selector.is_match(&idx) {
                        rule.enabled = enabled;
                        n += 1;
                    }
                }
            }
        }
        n
    }

    /// Toggle every `tags="picky"` rule (LT `level=picky` semantics:
    /// those rules are off at the default level and on in picky mode).
    /// Rules that are `default="off"` stay off regardless.
    pub fn set_picky_enabled(&mut self, on: bool) -> usize {
        let mut n = 0;
        for rule in self.rules.iter_mut() {
            if rule.picky {
                rule.enabled = on;
                n += 1;
            }
        }
        for rule in self.regex_rules.iter_mut() {
            if rule.picky {
                rule.enabled = on;
                n += 1;
            }
        }
        n
    }

    /// The loaded rules, for `check_server --dump-rules`: the pattern and `<regexp>`
    /// rules with their enabled flag, and the ids of the rules ported from Java.
    #[cfg(feature = "compile")]
    pub fn dump_rules(&self) -> serde_json::Value {
        let pattern: Vec<serde_json::Value> = self
            .rules
            .iter()
            .map(|r| {
                serde_json::json!({
                    "source": r.id().to_string(),
                    "enabled": r.enabled(),
                })
            })
            .collect();
        let regex: Vec<String> = self
            .regex_rules
            .iter()
            .map(|r| r.source.clone())
            .collect();
        let builtins =
            crate::builtins::builtin_ids(self.builtin_lang.as_deref(), &self.filter_data);
        serde_json::json!({ "pattern": pattern, "regex": regex, "builtins": builtins })
    }

    fn builtin_suggestions(
        &self,
        sentence: &Sentence,
        ctx: &crate::builtins::TextRuleContext,
        clock: &Clock,
    ) -> Vec<Suggestion> {
        let lang = self.builtin_lang.as_deref();
        let mut out = Vec::new();
        let mut run = |rule: &dyn Fn() -> Vec<Suggestion>| {
            if !clock.over() {
                out.extend(rule());
            }
        };
        run(&|| crate::builtins::uppercase_sentence_start(sentence, ctx, self.builtin_lang.as_deref()));
        // text-level families ported from LT 6.5 (task-4)
        run(&|| crate::builtins::double_punctuation(sentence, lang));
        run(&|| crate::builtins::multiple_whitespace(sentence, lang));
        run(&|| crate::builtins::comma_parenthesis_whitespace(sentence, lang));
        run(&|| match &ctx.unpaired {
            Some(found) => found.clone(),
            None => crate::builtins::unpaired_brackets(sentence, lang),
        });
        run(&|| crate::builtins::a_vs_an(sentence, lang));
        run(&|| crate::builtins::es_question_mark(sentence, lang));
        run(&|| {
            let speller = self.filter_data.speller.as_ref();
            crate::builtins::compounds(sentence, lang, speller, ctx.tagger.as_deref())
        });
        run(&|| crate::builtins::specific_case(sentence, lang));
        let tokens: Vec<_> = sentence.iter().collect();
        // SimpleReplaceRule phrase tables: case-sensitive multiword lookup;
        // ids are the table prefix (optionally with a sub-rule suffix
        // derived from the wrong phrase, like LT's per-entry ids). The last
        // word of a phrase may carry trailing punctuation (nl replace.txt
        // stores full sentences like "... beschermt.") — the span extends
        // through matching punctuation tokens, mirroring LT's own
        // tokenized-phrase match.
        let punct_tail = |w: &str| -> (String, String) {
            let trimmed = w.trim_end_matches(|c: char| !c.is_alphanumeric());
            if trimmed.is_empty() {
                // fully-punctual entries (ar '⁉') must match as-is
                return (w.to_string(), String::new());
            }
            let tail = &w[trimmed.len()..];
            (trimmed.to_string(), tail.to_string())
        };
        if let Some(tables) = self.filter_data.simple_replace.as_ref() {
            for table in tables {
                if clock.over() {
                    break;
                }
                for (i, token) in tokens.iter().enumerate() {
                    let candidates = match table.by_first_word.get(token.word().as_str()) {
                        Some(c) => c,
                        None => continue,
                    };
                    for (wrong, corrects) in candidates {
                        let words: Vec<&str> = wrong.split_whitespace().collect();
                        if words.len() > tokens.len() - i {
                            continue;
                        }
                        let (last_core, last_tail) = punct_tail(words[words.len() - 1]);
                        let matches = words.iter().enumerate().all(|(k, w)| {
                            let w = if k + 1 == words.len() { last_core.as_str() } else { *w };
                            tokens[i + k].word().as_str() == w
                                && (k == 0 || tokens[i + k].has_space_before())
                        });
                        if !matches {
                            continue;
                        }
                        let mut end_tok = i + words.len() - 1;
                        if !last_tail.is_empty() {
                            // consume following punctuation tokens that match
                            // the phrase's trailing punctuation
                            for c in last_tail.chars() {
                                let next = end_tok + 1;
                                if next < tokens.len()
                                    && tokens[next].word().as_str().starts_with(c)
                                    && tokens[next].word().as_str().chars().all(|x| !x.is_alphanumeric())
                                {
                                    end_tok = next;
                                } else {
                                    break;
                                }
                            }
                        }
                        let span = Span::from_positions(
                            tokens[i].span().start(),
                            tokens[end_tok].span().end(),
                        );
                        let sub_id = if table.sub_ids {
                            format!(
                                "{}_{}",
                                table.prefix,
                                wrong
                                    .to_uppercase()
                                    .chars()
                                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                                    .collect::<String>()
                            )
                        } else {
                            table.prefix.clone()
                        };
                        out.push(Suggestion::new(
                            sub_id,
                            format!("Possible mistake: did you mean \"{}\"?", corrects[0]),
                            span,
                            corrects.clone(),
                        ));
                        break;
                    }
                }
            }
        }
        if !clock.over() {
            out.extend(crate::builtins::word_repeat(sentence, lang));
        }
        if let Some(lang) = lang {
            let start = sentence.span().byte().start;
            for suggestion in &mut out {
                let span = suggestion.span().byte();
                let message = sentence
                    .text()
                    .get(span.start - start..span.end - start)
                    .and_then(|flagged| {
                        crate::builtins::localized_message(lang, suggestion.source(), flagged)
                    });
                if let Some(message) = message {
                    suggestion.set_message(message);
                }
            }
        }
        out
    }

    pub fn apply(&self, sentence: &Sentence) -> Vec<Suggestion> {
        self.apply_with_context(sentence, &crate::builtins::TextRuleContext::default())
    }

    /// Like [Rules::apply], with the text-level context of the built-in rules
    /// (position of this sentence within the checked text).
    pub fn apply_with_context(
        &self,
        sentence: &Sentence,
        ctx: &crate::builtins::TextRuleContext,
    ) -> Vec<Suggestion> {
        self.apply_selected(sentence, ctx, Run::DEFAULT)
    }

    fn apply_selected(
        &self,
        sentence: &Sentence,
        ctx: &crate::builtins::TextRuleContext,
        run: Run,
    ) -> Vec<Suggestion> {
        let plain_sentence = sentence;
        let sentence = MatchSentence::with_clock(sentence, run.clock);

        let mut output: Vec<(usize, Suggestion)> = self
            .rules
            .maybe_par_iter()
            .enumerate()
            // these need the whole text: `repeated_matches`
            .filter(|(_, rule)| rule.repetition.is_none())
            .filter(|(i, rule)| match run.only {
                Some(id) => rule.id().to_string() == id,
                None => rule.enabled() && self.fits(*i, run.variants),
            })
            // a rule that would start after the time limit does not
            .filter(|_| !run.clock.over())
            .map(|(i, rule)| {
                let mut output = Vec::new();

                for suggestion in rule.apply_with_synth(
                    &sentence,
                    self.synth.as_deref(),
                    Some(&self.filter_data),
                ) {
                    output.push((i, suggestion));
                }

                output
            })
            .flatten()
            .collect();

        // LT's `SimpleReplaceRule` for Spanish skips the words it knows
        if self.builtin_lang.as_deref() == Some("es") {
            let skipped: Vec<_> = plain_sentence
                .iter()
                .filter(|t| crate::builtins::is_tagged_or_ignored(t))
                .map(|t| t.span().byte().start)
                .collect();
            output.retain(|(_, suggestion)| {
                !suggestion.source().starts_with("ES_SIMPLE_REPLACE/")
                    || !skipped.contains(&suggestion.span().byte().start)
            });
        }

        let start = plain_sentence.span().byte().start;
        output.retain(|(_, s)| {
            let before = &plain_sentence.text()[..s.span().byte().start - start];
            stands_in_the_line(s.source(), before, ctx)
        });

        for (i, suggestion) in self.builtin_suggestions(plain_sentence, ctx, run.clock)
            .into_iter()
            .chain(ctx.text_level.iter().cloned())
            .enumerate()
            .map(|(j, sugg)| (self.rules.len() + j, sugg))
        {
            output.push((i, suggestion));
        }

        // rule-level <regexp> rules (regex-on-sentence-text); indices after
        // the built-ins so pattern rules and built-ins keep winning equal-
        // span ties, mirroring LT's text-level-rule ordering
        for (i, suggestion) in self
            .regex_rules
            .iter()
            .filter(|rule| run.only.map_or(rule.enabled, |id| rule.source == id))
            .filter(|_| !run.clock.over())
            .flat_map(|rule| rule.apply(plain_sentence.text(), run.clock.deadline))
            // these count from the start of the sentence, all others from that of the text
            .map(|sugg| sugg.rshift(plain_sentence.span().start()))
            .enumerate()
            .map(|(k, sugg)| (self.rules.len() + 1_000_000 + k, sugg))
        {
            output.push((i, suggestion));
        }

        let n_pattern_rules = self.rules.len();
        output.sort_by(|(ia, a), (ib, b)| {
            a.span()
                .char()
                .start
                .cmp(&b.span().char().start)
                // tiers preserve the validated cross-family outcomes:
                // text-level built-ins first (a pattern or speller match at
                // the same span replaces them, as on the server), then
                // rule-level <regexp> rules, then pattern rules ascending
                // (grammar order) — among pattern rules the later rule
                // survives an equal-span tie like LT's stable sort does.
                .then_with(|| {
                    let rank = |i: usize, s: &Suggestion| {
                        // a Java rule in LT, so it goes before those of grammar.xml
                        if s.source().starts_with("EN_SIMPLE_REPLACE/") {
                            0
                        } else if i < n_pattern_rules {
                            2
                        } else if i >= n_pattern_rules + 1_000_000 {
                            1
                        } else {
                            0
                        }
                    };
                    rank(*ia, a)
                        .cmp(&rank(*ib, b))
                        .then_with(|| ia.cmp(ib))
                })
        });

        // Port of LT's CleanOverlappingFilter (the HTTP server always runs
        // with it): walk the position-sorted matches, drop overlapping ones -
        // ties resolved by longer match, then by the later match in list
        // order (LT appends the text-level built-ins after the sentence
        // rules, so with an exactly equal span the later rule - or the
        // built-in - wins, e.g. nl keeps IETS_KLEINS over GEURIGS_GURIGS).
        let suggestions: Vec<_> = output
            .into_iter()
            .map(|(_, suggestion)| {
                suggestion
                    .span()
                    .clone()
                    .lshift(sentence.span().start());
                suggestion
            })
            .collect();

        match run.only {
            // built-ins have no switch: drop the ones that were not asked for
            // some built-in matches carry the phrase after the rule id
            Some(id) => suggestions
                .into_iter()
                .filter(|s| {
                    s.source() == id
                        || ((id.ends_with("_COMPOUNDS")
                            || crate::text_rules::ids(self.builtin_lang.as_deref()).contains(&id))
                            && s.source().starts_with(&format!("{}_", id)))
                })
                .collect(),
            None => clean_all(suggestions, self.builtin_lang.as_deref()),
        }
    }

    /// Compute the suggestions for a text by checking all rules.
    pub fn suggest(&self, text: &str, tokenizer: &Tokenizer) -> Vec<Suggestion> {
        self.suggest_selected(text, tokenizer, Run::DEFAULT)
    }

    /// Like [Rules::suggest], with the time and the variant of English of one check.
    /// Without `variant`, American and British spellings are both right. No work starts
    /// after `deadline`: the matches found until then are returned.
    pub fn check(
        &self,
        text: &str,
        tokenizer: &Tokenizer,
        variant: Option<Variant>,
        deadline: Option<Instant>,
    ) -> Checked {
        let clock = Clock { deadline };
        let variants = variant.map_or(Variants::Both, Variants::One);
        let suggestions =
            self.suggest_selected(text, tokenizer, Run { only: None, variants, clock: &clock });
        Checked { suggestions, complete: !clock.over() }
    }

    /// Whether the rule at `index` runs in this variant of English.
    fn fits(&self, index: usize, variants: Variants) -> bool {
        variants.american() || !self.american.get(index).copied().unwrap_or(false)
    }

    /// The matches of one rule (`CATEGORY/GROUP/N` or a built-in id), even if it is
    /// off by default or another rule would win the overlap.
    pub fn suggest_only(&self, text: &str, tokenizer: &Tokenizer, id: &str) -> Vec<Suggestion> {
        self.suggest_selected(text, tokenizer, Run { only: Some(id), ..Run::DEFAULT })
    }

    /// Port of LT's `RepeatedPatternRule`: the matches of the rules with `min_prev_matches`
    /// that have enough earlier matches of their group close by.
    fn repeated_matches(&self, sentences: &[Sentence], run: Run) -> Vec<Suggestion> {
        // "CATEGORY/GROUP/N" -> "CATEGORY/GROUP"
        let group = |id: &str| id.rsplitn(2, '/').last().unwrap_or(id).to_string();
        let mut groups: std::collections::BTreeMap<String, Vec<(&Rule, (usize, usize))>> =
            Default::default();
        for (i, rule) in self.rules.iter().enumerate() {
            if let Some(limits) = rule.repetition {
                let id = group(&rule.id().to_string());
                let runs = match run.only {
                    Some(only) => group(only) == id,
                    None => rule.enabled() && self.fits(i, run.variants),
                };
                if runs {
                    groups.entry(id).or_default().push((rule, limits));
                }
            }
        }
        if groups.is_empty() {
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut seen: Vec<_> =
            groups.iter().map(|_| crate::text_rules::Repetitions::default()).collect();
        let mut tokens_before = 0;
        for sentence in sentences {
            let starts: Vec<usize> = sentence.iter().map(|t| t.span().byte().start).collect();
            let matched = MatchSentence::with_clock(sentence, run.clock);
            for (rules, seen) in groups.values().zip(&mut seen) {
                let mut found: Vec<Suggestion> = Vec::new();
                let mut limits_of = std::collections::HashMap::new();
                for (rule, limits) in rules {
                    if run.clock.over() {
                        return out;
                    }
                    limits_of.insert(rule.id().to_string(), *limits);
                    found.extend(rule.apply_with_synth(
                        &matched,
                        self.synth.as_deref(),
                        Some(&self.filter_data),
                    ));
                }
                found.sort_by_key(|s| s.span().byte().start);
                for suggestion in filter_same_group(found) {
                    let from = suggestion.span().byte().start;
                    let token = tokens_before + starts.iter().filter(|s| **s < from).count();
                    let limits = limits_of.get(suggestion.source()).copied().unwrap_or((0, 0));
                    if seen.add(token, limits) {
                        out.push(suggestion);
                    }
                }
            }
            tokens_before += starts.len();
        }
        out
    }

    /// Whether a text opens with a dash and a space, and its first line has no comment of the
    /// narrator: that is the item of a list and not dialogue.
    fn is_list_item(&self, text: &str, sentences: &[Sentence], run: Run) -> bool {
        let line = text.trim_start();
        let mut start = line.chars();
        let dash = start.next().unwrap_or(' ');
        if !crate::dialogue::DASHES.contains(&dash) || !start.next().map_or(false, char::is_whitespace) {
            return false;
        }
        // the Academy writes "— expresiva," in a list; "— Hola" is dialogue more often
        if dash == '—' && !start.find(|c| !c.is_whitespace()).map_or(false, char::is_lowercase) {
            return false;
        }
        let opening = text.len() - line.len();
        let end = line.find(&['\n', '\r'][..]).map_or(text.len(), |i| opening + i);
        let rules: Vec<_> =
            self.rules.iter().filter(|rule| rule.id().to_string().starts_with(COMMENT)).collect();
        !sentences
            .iter()
            .take_while(|s| s.span().byte().start < end && !run.clock.over())
            .any(|sentence| {
                let sentence = MatchSentence::with_clock(sentence, run.clock);
                rules
                    .iter()
                    .flat_map(|r| r.apply_with_synth(&sentence, self.synth.as_deref(), Some(&self.filter_data)))
                    .any(|s| s.span().byte().start > opening && s.span().byte().start < end)
            })
    }

    fn suggest_selected(
        &self,
        text: &str,
        tokenizer: &Tokenizer,
        run: Run,
    ) -> Vec<Suggestion> {
        if text.is_empty() {
            return Vec::new();
        }
        // the horizontal bar, which some use for the dash, has the same length in UTF-8 and UTF-16
        if self.builtin_lang.as_deref() == Some("es") && text.contains('―') {
            return self.suggest_selected(&text.replace('―', "—"), tokenizer, run);
        }

        use crate::rule::post_filter::PostFilter;

        // rule group id -> rule IDs to check, for rules carrying
        // SuppressIfAnyRuleMatchesFilter (runs here because it needs the
        // whole rule set and the tokenizer)
        let suppress_specs: std::collections::HashMap<String, Vec<String>> = self
            .rules
            .iter()
            .filter_map(|rule| {
                if let Some(PostFilter::SuppressIfAny { rule_ids }) = &rule.post_filter {
                    Some((
                        rule.id.to_string().split('/').nth(1)?.to_string(),
                        rule_ids.clone(),
                    ))
                } else {
                    None
                }
            })
            .collect();

        let mut suggestions = Vec::new();

        // get suggestions sentence by sentence, carrying the text-level state
        // LT's text-level built-in rules see (previous sentence's last token,
        // numbered-list detection)
        let sentences = tokenizer.pipe_all(text, run.clock);
        // the rules on the whole text need all of it
        if run.clock.over() {
            return suggestions;
        }
        let mut prev_last_token: Option<String> = None;
        let mut prev_numbered_list = false;
        let mut line = crate::dialogue::Line::default();
        let is_list_item = self.is_list_item(text, &sentences, run);

        let unpaired = match self.builtin_lang.as_deref() {
            Some(lang @ ("es" | "en")) => Some(crate::builtins::unpaired_in_text(
                &sentences, text, 0, lang,
            )),
            _ => None,
        };

        let mut text_level =
            crate::text_rules::matches(text, &sentences, self.builtin_lang.as_deref(), run.variants, self.filter_data.speller.as_ref(), run.clock);
        text_level.extend(self.repeated_matches(&sentences, run));

        let mut contexts = Vec::with_capacity(sentences.len());
        for (i, sentence) in sentences.iter().enumerate() {
            // where this sentence's matches start: up to the next one, the first from 0
            let from = if i == 0 { 0 } else { sentence.span().byte().start };
            let to = sentences
                .get(i + 1)
                .map_or(usize::MAX, |next| next.span().byte().start);
            let in_sentence = |found: &[Suggestion]| -> Vec<Suggestion> {
                let here = |s: &&Suggestion| (from..to).contains(&s.span().byte().start);
                found.iter().filter(here).cloned().collect()
            };
            contexts.push(crate::builtins::TextRuleContext {
                is_only_sentence: sentences.len() == 1,
                prev_last_token: prev_last_token.clone(),
                prev_numbered_list,
                previous_text: i.checked_sub(1).map_or("", |i| sentences[i].text()).to_string(),
                line: line.clone(),
                is_list_item,
                tagger: Some(tokenizer.tagger().clone()),
                unpaired: unpaired.as_ref().map(|found| in_sentence(found)),
                text_level: in_sentence(&text_level),
            });
            line.read(sentence.text());
            prev_last_token = crate::builtins::last_significant_token(sentence);
            prev_numbered_list = crate::builtins::is_numbered_list_item(sentence.text());
        }

        let check = |(sentence, ctx): (&Sentence, &crate::builtins::TextRuleContext)| {
            if run.clock.over() {
                return Vec::new();
            }
            let mut sentence_suggestions = self.apply_selected(sentence, ctx, run);

            if !suppress_specs.is_empty() {
                sentence_suggestions.retain(|suggestion| {
                    let group = suggestion
                        .source()
                        .split('/')
                        .nth(1)
                        .unwrap_or(suggestion.source())
                        .to_string();
                    let rule_ids = match suppress_specs.get(&group) {
                        Some(ids) => ids,
                        None => return true,
                    };

                    let sent_start = sentence.span().byte().start;
                    let from = suggestion.span().byte().start - sent_start;
                    let to = suggestion.span().byte().end - sent_start;
                    let sentence_text = sentence.text();

                    // LT: suppress if ANY replacement makes one of the
                    // listed rules match the re-analyzed sentence (first
                    // sentence) overlapping the original span
                    for replacement in suggestion.replacements() {
                        let new_sentence = format!(
                            "{}{}{}",
                            &sentence_text[..from],
                            replacement,
                            &sentence_text[to..]
                        );
                        let new_first = tokenizer.pipe_until(&new_sentence, run.clock).next();
                        if let Some(new_first) = new_first {
                            for other in self.apply_selected(&new_first, ctx, Run { only: None, ..run }) {
                                if !rule_ids
                                    .iter()
                                    .any(|id| {
                                        other.source().split('/').nth(1) == Some(id.as_str())
                                    })
                                {
                                    continue;
                                }
                                let (ofrom, oto) = (
                                    other.span().byte().start,
                                    other.span().byte().end,
                                );
                                if ofrom <= to && oto >= from {
                                    return false;
                                }
                            }
                        }
                    }
                    // out of time: the rule that drops this alert may not have run
                    !run.clock.over()
                });
            }

            sentence_suggestions
        };
        let pairs: Vec<_> = sentences.iter().zip(&contexts).collect();
        let found: Vec<_> = pairs.into_maybe_par_iter().map(check).collect();
        suggestions.extend(found.into_iter().flatten());

        if self.builtin_lang.as_deref() == Some("en")
            && run.only.map_or(true, |id| id == "SENTENCE_WHITESPACE")
            && !run.clock.over()
        {
            suggestions.extend(crate::builtins::sentence_whitespace(&sentences));
        }
        suggestions
    }

    /// Correct a text by first tokenizing, then finding all suggestions and choosing the first replacement of each suggestion.
    pub fn correct(&self, text: &str, tokenizer: &Tokenizer) -> String {
        let suggestions = self.suggest(text, tokenizer);
        apply_suggestions(text, &suggestions)
    }
}

/// Correct a text by applying suggestions to it.
/// In the case of multiple possible replacements, always chooses the first one.
pub fn apply_suggestions(text: &str, suggestions: &[Suggestion]) -> String {
    let mut offset: isize = 0;
    let mut chars: Vec<_> = text.chars().collect();

    for suggestion in suggestions {
        // some matches only flag the text
        let replacement: Vec<_> = match suggestion.replacements().first() {
            Some(first) => first.chars().collect(),
            None => continue,
        };
        chars.splice(
            (suggestion.span().char().start as isize + offset) as usize
                ..(suggestion.span().char().end as isize + offset) as usize,
            replacement.iter().cloned(),
        );
        offset = offset + replacement.len() as isize - suggestion.span().char().len() as isize;
    }

    chars.into_iter().collect()
}

/// An iterator over references to rules.
pub struct RulesIter<'a> {
    selector: Option<&'a Selector>,
    inner: std::slice::Iter<'a, Rule>,
}

impl<'a> Iterator for RulesIter<'a> {
    type Item = &'a Rule;
    fn next(&mut self) -> Option<Self::Item> {
        let selector = self.selector.as_ref();

        self.inner
            .find(|rule| selector.map_or(true, |s| s.is_match(rule.id())))
    }
}

/// An iterator over mutable references to rules.
pub struct RulesIterMut<'a> {
    selector: Option<&'a Selector>,
    inner: std::slice::IterMut<'a, Rule>,
}

impl<'a> Iterator for RulesIterMut<'a> {
    type Item = &'a mut Rule;
    fn next(&mut self) -> Option<Self::Item> {
        let selector = self.selector.as_ref();

        self.inner
            .find(|rule| selector.map_or(true, |s| s.is_match(rule.id())))
    }
}

impl IntoIterator for Rules {
    type Item = Rule;
    type IntoIter = std::vec::IntoIter<Rule>;
    fn into_iter(self) -> Self::IntoIter {
        self.rules.into_iter()
    }
}

impl<R> FromIterator<R> for Rules
where
    R: Into<Rule>,
{
    fn from_iter<I: IntoIterator<Item = R>>(iter: I) -> Self {
        let rules: Vec<Rule> = iter.into_iter().map(|x| x.into()).collect();
        Self {
            rules,
            synth: None,
            filter_data: Default::default(),
            builtin_lang: None,
            regex_rules: Vec::new(),
            american: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_that_can_be_hidden_removes_no_other() {
        let of = |source: &str, chars: std::ops::Range<usize>| {
            Suggestion::new(source.into(), String::new(), Span::new(chars.clone(), chars), vec!["x".into()])
        };
        let others = || vec![of("A/B/1", 0..4), of("A/B/0", 3..9)];
        let ids = |found: Vec<Suggestion>| -> Vec<String> {
            found.iter().map(|s| s.source().to_string()).collect()
        };
        assert_eq!(ids(clean_all(others(), Some("es"))), ["A/B/1"]);
        for own in ["CORYLUS_PRONOUNS/P/0", "CORYLUS_REDUNDANCY/P/0"] {
            // between two of one group, and longer than both
            let mut found = others();
            found.insert(1, of(own, 2..30));
            assert_eq!(ids(clean_all(found, Some("es"))), ["A/B/1"]);
            // where there is no other, it stays in its place
            let mut found = others();
            found.push(of(own, 9..11));
            found.push(of("A/C/0", 12..14));
            assert_eq!(ids(clean_all(found, Some("es"))), ["A/B/1", own, "A/C/0"]);
        }
    }
}
