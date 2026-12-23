use crate::{
    types::*,
    utils::regex::{CaptureMatches, Regex},
};
use serde::{Deserialize, Serialize};
pub mod composition;

use composition::{Composition, GraphId, Group, MatchGraph, MatchSentence};

/// An antipattern with an optional unification constraint (LT allows
/// `<unify>` inside `<antipattern>`).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AntiPattern {
    pub(crate) composition: Composition,
    pub(crate) unification: Option<crate::rule::Unification>,
    /// first and last element of the marker
    pub(crate) start: GraphId,
    pub(crate) end: GraphId,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TokenEngine {
    pub(crate) composition: Composition,
    pub(crate) antipatterns: Vec<AntiPattern>,
}

impl TokenEngine {
    /// Character spans of the antipatterns found in the sentence.
    fn antipattern_spans(
        &self,
        sentence: &MatchSentence,
        immunized: &[bool],
    ) -> Vec<std::ops::Range<usize>> {
        let mut spans = Vec::new();
        for antipattern in &self.antipatterns {
            for i in (0..sentence.len()).take_while(|i| !sentence.clock().over_at(*i)) {
                if let Some(graph) = antipattern.composition.apply(sentence, i, immunized) {
                    if antipattern
                        .unification
                        .as_ref()
                        .map_or(true, |u| u.keep(&graph, sentence))
                    {
                        let start = graph.by_id(antipattern.start).span.char().start;
                        let end = graph.by_id(antipattern.end).span.char().end;
                        spans.push(start..end);
                    }
                    if sentence.clock().over() {
                        return spans;
                    }
                }
            }
        }
        spans
    }

    /// All matches, one per start token. LT handles antipatterns in two ways: in grammar rules
    /// their tokens cannot be matched, in disambiguation rules they rule out any match
    /// they touch.
    fn matches<'t>(&'t self, sentence: &'t MatchSentence, usage: Usage) -> Vec<MatchGraph<'t>> {
        let all = |immunized: &[bool]| {
            let mut found = Vec::new();
            for i in (0..sentence.len()).take_while(|i| !sentence.clock().over_at(*i)) {
                if let Some(graph) = self.composition.apply(sentence, i, immunized) {
                    found.push(graph);
                    // a match goes over the whole sentence, which can be long
                    if sentence.clock().over() {
                        break;
                    }
                }
            }
            found
        };

        let mut matches = all(&[]);
        if matches.is_empty() {
            return matches;
        }

        let mut immunized: Vec<_> = sentence
            .iter()
            .map(|token| token.chunks().iter().any(|x| x == "_immunized"))
            .collect();

        match usage {
            Usage::Disambiguation => {
                let spans = self.antipattern_spans(sentence, &immunized);
                matches.retain(|graph| {
                    let start = graph.by_index(0).span.char().start;
                    let end = graph.by_index(graph.groups().len() - 1).span.char().end;
                    !spans.iter().any(|x| x.start <= end && start <= x.end)
                });
            }
            Usage::Grammar => {
                for (i, span) in self.antipattern_spans(sentence, &[]).into_iter().enumerate() {
                    if sentence.clock().over_at(i) {
                        break;
                    }
                    for (is_immunized, token) in immunized.iter_mut().zip(sentence.iter()) {
                        let token = token.span().char();
                        *is_immunized |= token.start >= span.start && token.end <= span.end;
                    }
                }
                if immunized.iter().any(|x| *x) {
                    matches = all(&immunized);
                }
            }
        }
        // without all its antipatterns a rule gives false matches
        if sentence.clock().over() {
            matches.clear();
        }
        matches
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Usage {
    Grammar,
    Disambiguation,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Engine {
    Token(TokenEngine),
    // regex with the `fancy_regex` backend is large on the stack
    Text(
        Box<Regex>,
        #[serde(serialize_with = "crate::utils::in_key_order")] DefaultHashMap<GraphId, usize>,
    ),
}

struct TextMatches<'a, 't> {
    byte_idx_to_char_idx: DefaultHashMap<usize, usize>,
    id_to_idx: &'a DefaultHashMap<GraphId, usize>,
    captures: CaptureMatches<'a, 't>,
}

enum InnerMatches<'a: 't, 't> {
    Token(std::vec::IntoIter<MatchGraph<'t>>),
    Text(TextMatches<'a, 't>),
}

pub struct EngineMatches<'a, 't> {
    sentence: &'t MatchSentence<'t>,
    inner: InnerMatches<'a, 't>,
}

impl<'a, 't> Iterator for EngineMatches<'a, 't> {
    type Item = MatchGraph<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        let sentence = self.sentence;

        match &mut self.inner {
            InnerMatches::Token(inner) => inner.next(),
            InnerMatches::Text(inner) => inner.captures.next().map(|captures| {
                let bi_to_ci = &inner.byte_idx_to_char_idx;
                let mut groups = Vec::new();

                for group in captures.iter() {
                    if let Some(group) = group {
                        let byte_span = group.start()..group.end();

                        let char_start = *bi_to_ci
                            .get(&byte_span.start)
                            .expect("byte index is at char boundary");
                        let char_end = *bi_to_ci
                            .get(&byte_span.end)
                            .expect("byte index is at char boundary");

                        groups.push(Group::new(
                            Span::new(byte_span, char_start..char_end)
                                .rshift(sentence.span().start()),
                        ));
                    } else {
                        groups.push(Group::new(Span::default()));
                    }
                }

                MatchGraph::new(groups, inner.id_to_idx)
            }),
        }
    }
}

impl Engine {
    pub fn get_matches<'a, 't>(
        &'a self,
        sentence: &'t MatchSentence,
        usage: Usage,
    ) -> EngineMatches<'a, 't> {
        let inner = match &self {
            Engine::Token(engine) => {
                InnerMatches::Token(engine.matches(sentence, usage).into_iter())
            }
            Engine::Text(regex, id_to_idx) => {
                let mut bi_to_ci: DefaultHashMap<usize, usize> = sentence
                    .text()
                    .char_indices()
                    .enumerate()
                    .map(|(ci, (bi, _))| (bi, ci))
                    .collect();
                bi_to_ci.insert(sentence.text().len(), bi_to_ci.len());

                InnerMatches::Text(TextMatches {
                    byte_idx_to_char_idx: bi_to_ci,
                    id_to_idx,
                    captures: regex.captures_iter_until(sentence.text(), sentence.clock().deadline),
                })
            }
        };

        EngineMatches {
            sentence,
            inner,
        }
    }
}
