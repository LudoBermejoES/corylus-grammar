//! Rule-level `<regexp>` rules (LT's regex-on-sentence-text rules, e.g. de
//! `GENANT_SPELLING_RULE`, gl `UNITS_OF_MEASURE_SPACING`). The regex runs
//! against the raw sentence text (not tokens); each match becomes a
//! suggestion whose span is the whole match. `\N` backrefs and
//! `<match no="N"/>` elements refer to capture groups.

use crate::types::{Position, Span, Suggestion};
use crate::utils::regex::Regex;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// A rule-level regexp rule as compiled into the rules binary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegexRuleDef {
    /// Suggestion source id, `"CATEGORY/RULE_ID[/n]"` like pattern rules.
    pub source: String,
    /// The pattern, already converted from the Java dialect (and `(?i)`
    /// prefixed unless the rule is `case_sensitive="yes"`).
    pub regex: Regex,
    /// Replacement alternatives: the parts of each `<suggestion>`.
    pub suggestions: Vec<Vec<RegexSugPart>>,
    pub message: String,
    pub enabled: bool,
    /// `<regexp mark="N">`: the capture group the match covers, 0 for all of it
    pub mark: usize,
    /// LT `tags="picky"`: off at the default level, on in picky mode.
    #[serde(default)]
    pub picky: bool,
    /// LT `RegexAntiPatternFilter`: no match where one of these covers either end of it.
    pub antipatterns: Vec<Regex>,
}

/// One part of a `<suggestion>` element.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RegexSugPart {
    /// Literal text.
    Lit(String),
    /// `\N` backref or plain `<match no="N"/>`: the text of capture group N.
    Group(usize),
    /// `<match no="N" regexp_match=".." regexp_replace=".."/>`: group N's
    /// text with the first inner-regex match replaced.
    GroupMatch {
        group: usize,
        regex: Regex,
        replace: Vec<ReplacePart>,
        /// `case_conversion="startupper"`
        upper_first: bool,
    },
}

/// `$k` backref or literal in a `regexp_replace`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ReplacePart {
    Lit(String),
    Ref(usize),
}

impl RegexRuleDef {
    /// Run the rule over a sentence text: one suggestion per regex match.
    /// The matches end at `deadline`.
    pub(crate) fn apply(&self, text: &str, deadline: Option<Instant>) -> Vec<Suggestion> {
        let mut out = Vec::new();
        for caps in self.regex.captures_iter_until(text, deadline) {
            let whole = match caps.get(0) {
                Some(m) => m,
                None => continue,
            };
            // never emit empty-span suggestions (a pattern that can match
            // empty would otherwise fire at every position)
            if whole.as_str().is_empty() {
                continue;
            }
            let marked = caps.get(self.mark).unwrap_or(whole);
            let covers = |at: usize| {
                move |m: crate::utils::regex::Match| m.start() <= at && m.end() >= at
            };
            if self.antipatterns.iter().any(|regex| {
                regex.find_iter(text).any(|m| covers(marked.start())(m))
                    || regex.find_iter(text).any(|m| covers(marked.end())(m))
            }) {
                continue;
            }
            let group_text =
                |n: usize| caps.get(n).map(|m| m.as_str()).unwrap_or_default().to_string();

            let mut replacements = Vec::with_capacity(self.suggestions.len());
            for parts in &self.suggestions {
                let mut rendered = String::new();
                for part in parts {
                    match part {
                        RegexSugPart::Lit(s) => rendered.push_str(s),
                        RegexSugPart::Group(n) => rendered.push_str(&group_text(*n)),
                        RegexSugPart::GroupMatch {
                            group,
                            regex,
                            replace,
                            upper_first,
                        } => {
                            let mut result = group_text(*group);
                            // the first inner match is replaced, the rest of the group stays
                            if let Some(c) = regex.captures(&result) {
                                let by: String = replace
                                    .iter()
                                    .map(|part| match part {
                                        ReplacePart::Lit(s) => s.as_str(),
                                        ReplacePart::Ref(n) => {
                                            c.get(*n).map(|m| m.as_str()).unwrap_or_default()
                                        }
                                    })
                                    .collect();
                                if let Some(m) = c.get(0) {
                                    result = format!(
                                        "{}{}{}",
                                        &result[..m.start()],
                                        by,
                                        &result[m.end()..]
                                    );
                                }
                            }
                            if *upper_first {
                                let mut chars = result.chars();
                                if let Some(first) = chars.next() {
                                    result = first.to_uppercase().chain(chars).collect();
                                }
                            }
                            rendered.push_str(&result);
                        }
                    }
                }
                replacements.push(rendered);
            }

            let char_start = text[..marked.start()].chars().count();
            let span = Span::from_positions(
                Position {
                    byte: marked.start(),
                    char: char_start,
                },
                Position {
                    byte: marked.end(),
                    char: char_start + marked.as_str().chars().count(),
                },
            );
            out.push(Suggestion::new(
                self.source.clone(),
                self.message.clone(),
                span,
                replacements,
            ));
        }
        out
    }
}
