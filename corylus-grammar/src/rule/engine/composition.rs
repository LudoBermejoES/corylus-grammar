use std::{iter, sync::Arc};

use crate::{
    tokenizer::tag::Tagger,
    types::*,
    utils::{
        clock::{Clock, ENDLESS},
        load,
        regex::Regex,
    },
};
use enum_dispatch::enum_dispatch;
use lazy_static::lazy_static;
use serde::{Deserialize, Deserializer, Serialize};
use unicase::UniCase;

type Context<'a, 't> = (&'a MatchSentence<'t>, &'a MatchGraph<'t>);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Matcher {
    pub matcher: either::Either<either::Either<String, GraphId>, Regex>,
    pub negate: bool,
    pub case_sensitive: bool,
    pub empty_always_false: bool,
    /// Transform applied to the referenced token's text for
    /// `<match no="N" regexp_match="..." regexp_replace="..."
    /// case_conversion="..."/>` used as pattern token content.
    /// Only meaningful for the `Right(GraphId)` variant.
    /// NOTE: always serialized (even `None`) — bincode is not
    /// self-describing, an omitted trailing field cannot be defaulted on
    /// read (UnexpectedEof), see matcher_subtransform_roundtrip test.
    #[serde(default)]
    pub sub_transform: Option<Box<SubTransform>>,
}

/// `<match no>` reference text transform (LT `Match` attributes).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SubTransform {
    /// Java-style regex the reference text must match
    pub regex: Option<Regex>,
    /// Replacement template (`$1` group refs) applied on match
    pub replace: Option<String>,
    /// `startlower` / `startupper` case conversion
    pub case: Option<String>,
    /// The reference stands for its forms with another tag
    pub form: Option<FormOf>,
}

/// `<match no postag postag_replace>` in a pattern: the forms of the referenced token
/// that have a given tag.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FormOf {
    pub postag: Regex,
    pub replace: Option<String>,
}

impl FormOf {
    /// Whether `input` is such a form of `reference`. The tagger knows every form the
    /// synthesizer can build, so the lemma and tag of `input` answer it.
    fn is_match(&self, reference: &Token, input: &str, tagger: &Tagger) -> bool {
        let readings = reference.word().tags();

        tagger.get_tags(input).any(|form| {
            readings.iter().any(|reading| {
                if reading.lemma().as_str() != form.lemma().as_str() {
                    return false;
                }
                match &self.replace {
                    None => self.postag.is_match(form.pos().as_str()),
                    Some(replace) => {
                        self.postag.is_match(reading.pos().as_str())
                            && Regex::new(format!(
                                "^(?:{})$",
                                self.postag.replace_all(reading.pos().as_str(), replace)
                            ))
                            .is_match(form.pos().as_str())
                    }
                }
            })
        })
    }
}

impl SubTransform {
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        if let (Some(regex), Some(replace)) = (&self.regex, &self.replace) {
            if regex.is_match(&out) {
                // the port's Regex exposes java-like replace semantics via
                // replace_all with $N group refs
                out = regex.replace_all(&out, replace);
            }
        }
        match self.case.as_deref() {
            Some("startlower") => {
                let mut chars = out.chars();
                match chars.next() {
                    Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
                    None => out,
                }
            }
            Some("startupper") => {
                let mut chars = out.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => out,
                }
            }
            _ => out,
        }
    }
}

impl Matcher {
    pub fn is_slice_match<S: AsRef<str>>(
        &self,
        input: &[S],
        context: Option<Context>,
        case_sensitive: Option<bool>,
    ) -> bool {
        input
            .iter()
            .any(|x| self.is_match(x.as_ref(), context, case_sensitive))
    }

    pub fn is_match(
        &self,
        input: &str,
        context: Option<Context>,
        case_sensitive: Option<bool>,
    ) -> bool {
        if input.is_empty() {
            return if self.empty_always_false {
                false
            } else {
                self.negate
            };
        }
        let case_sensitive = case_sensitive.unwrap_or(self.case_sensitive);

        let matches = match &self.matcher {
            either::Left(string_or_idx) => match string_or_idx {
                // most comparisons end here
                either::Left(string) if string.is_ascii() && input.is_ascii() => {
                    if case_sensitive {
                        string == input
                    } else {
                        string.eq_ignore_ascii_case(input)
                    }
                }
                either::Left(string) => {
                    // LT treats the typographic apostrophe like the ASCII
                    // one when comparing token text ("were’re" ~ "were're")
                    let equal = |a: &str, b: &str| {
                        if case_sensitive {
                            a == b
                        } else {
                            UniCase::new(a) == UniCase::new(b)
                        }
                    };
                    equal(string, input)
                        || ((string.contains('\u{2019}') || input.contains('\u{2019}'))
                            && equal(
                                &string.replace('\u{2019}', "'"),
                                &input.replace('\u{2019}', "'"),
                            ))
                }
                either::Right(id) => {
                    let (sentence, graph) =
                        context.expect("context must be set for context-dependent matcher");

                    // LT counts tokens from the first one that matched, whatever the
                    // elements in between skipped or left out
                    graph
                        .first
                        .map(|first| first + id.0 - 1)
                        .filter(|index| *index < sentence.len())
                        .map(|index| sentence.index(index))
                        .map_or(false, |token| {
                            if let Some(form) =
                                self.sub_transform.as_ref().and_then(|x| x.form.as_ref())
                            {
                                return form.is_match(token, input, sentence.tagger());
                            }
                            let reference: std::borrow::Cow<str> = match &self.sub_transform {
                                Some(transform) => transform.apply(token.word().as_str()).into(),
                                None => std::borrow::Cow::Borrowed(token.word().as_str()),
                            };
                            if case_sensitive {
                                reference.as_ref() == input
                            } else {
                                UniCase::new(reference.as_ref()) == UniCase::new(input)
                            }
                        })
                }
            },
            either::Right(regex) => regex.is_match(input),
        };

        if self.negate {
            !matches
        } else {
            matches
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(crate) struct TextMatcher {
    pub(crate) matcher: Matcher,
    #[serde(serialize_with = "sorted_set", deserialize_with = "shared_set")]
    pub(crate) set: Option<Arc<DefaultHashSet<WordIdInt>>>,
}

/// See [crate::utils::in_key_order].
fn sorted_set<S: serde::Serializer>(
    set: &Option<Arc<DefaultHashSet<WordIdInt>>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let sorted = set.as_ref().map(|set| set.iter().collect::<std::collections::BTreeSet<_>>());
    sorted.serialize(serializer)
}

/// Equal word sets of one load share one allocation.
fn shared_set<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Arc<DefaultHashSet<WordIdInt>>>, D::Error> {
    let set = Option::<DefaultHashSet<WordIdInt>>::deserialize(deserializer)?;
    Ok(set.map(|set| {
        let mut ids: Vec<_> = set.iter().copied().collect();
        ids.sort_unstable();
        load::shared(ids, |_| Arc::new(set))
    }))
}

impl TextMatcher {
    pub fn is_match(
        &self,
        word_id: &WordId,
        context: Option<Context>,
        case_sensitive: Option<bool>,
    ) -> bool {
        if self.set.is_none() {
            return self
                .matcher
                .is_match(word_id.as_str(), context, case_sensitive);
        }

        if let Some(id) = word_id.id() {
            self.set.as_ref().unwrap().contains(id)
        } else {
            self.matcher
                .is_match(word_id.as_str(), context, case_sensitive)
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PosMatcher {
    pub mask: Mask,
}

/// Whether each tag matches, one bit per tag. Equal masks of one load share one
/// allocation. Serializes exactly like `Vec<bool>`.
#[derive(Debug, Clone)]
pub struct Mask {
    bits: Arc<[u64]>,
    len: u32,
}

impl Mask {
    fn get(&self, index: usize) -> bool {
        assert!(index < self.len as usize, "tag outside the mask");
        self.bits[index / 64] >> (index % 64) & 1 == 1
    }
}

impl From<Vec<bool>> for Mask {
    fn from(values: Vec<bool>) -> Self {
        let mut bits = vec![0u64; (values.len() + 63) / 64];
        for (i, _) in values.iter().enumerate().filter(|(_, x)| **x) {
            bits[i / 64] |= 1 << (i % 64);
        }
        Mask {
            bits: load::shared(bits, |bits| bits[..].into()),
            len: values.len() as u32,
        }
    }
}

impl Serialize for Mask {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq((0..self.len as usize).map(|i| self.get(i)))
    }
}

impl<'de> Deserialize<'de> for Mask {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<bool>::deserialize(deserializer).map(Mask::from)
    }
}

impl PosMatcher {
    pub fn is_match(&self, pos: &PosId) -> bool {
        self.mask.get(pos.id().value() as usize)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WordDataMatcher {
    pub(crate) pos_matcher: Option<PosMatcher>,
    pub(crate) inflect_matcher: Option<TextMatcher>,
    /// look at the first reading only
    pub(crate) first_only: bool,
}

impl WordDataMatcher {
    pub fn is_match(
        &self,
        input: &[WordData],
        context: Option<Context>,
        case_sensitive: Option<bool>,
    ) -> bool {
        let readings = if self.first_only {
            // the bare text of a tagged token is not a reading for LT
            let first = input.iter().position(|x| !x.pos().as_str().is_empty()).unwrap_or(0);
            &input[first.min(input.len())..input.len().min(first + 1)]
        } else {
            input
        };

        readings.iter().any(|x| {
            let pos_matches = self
                .pos_matcher
                .as_ref()
                .map_or(true, |m| m.is_match(x.pos()));

            // matching part-of-speech tag is faster than inflection, so check POS first and early exit if it doesn't match
            if !pos_matches {
                return false;
            }

            let inflect_matches = self
                .inflect_matcher
                .as_ref()
                .map_or(true, |m| m.is_match(x.lemma(), context, case_sensitive));

            // a tagged token also holds its bare text, which is not a reading for LT
            inflect_matches && (input.len() == 1 || !x.pos().as_str().is_empty())
        })
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Quantifier {
    pub min: usize,
    pub max: usize,
}

#[enum_dispatch]
pub trait Atomable: Send + Sync {
    fn is_match(&self, context: Context, position: usize) -> bool;
}

#[enum_dispatch(Atomable)]
#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum Atom {
    ChunkAtom(concrete::ChunkAtom),
    SpaceBeforeAtom(concrete::SpaceBeforeAtom),
    TextAtom(concrete::TextAtom),
    WordDataAtom(concrete::WordDataAtom),
    TrueAtom,
    FalseAtom,
    AndAtom,
    OrAtom,
    NotAtom,
    OffsetAtom,
}

pub mod concrete {
    use super::{Atomable, Context, Matcher, TextMatcher, WordDataMatcher};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Serialize, Deserialize, Clone)]
    pub struct TextAtom {
        pub(crate) matcher: TextMatcher,
    }

    impl Atomable for TextAtom {
        fn is_match(&self, context: Context, position: usize) -> bool {
            let (sentence, _) = context;

            self.matcher
                .is_match(&sentence.index(position).word().text(), Some(context), None)
        }
    }

    #[derive(Debug, Serialize, Deserialize, Clone)]
    pub struct ChunkAtom {
        pub(crate) matcher: Matcher,
    }

    impl Atomable for ChunkAtom {
        fn is_match(&self, context: Context, position: usize) -> bool {
            let (sentence, _) = context;

            self.matcher
                .is_slice_match(&sentence.index(position).chunks(), Some(context), None)
        }
    }

    #[derive(Debug, Serialize, Deserialize, Clone)]
    pub struct SpaceBeforeAtom {
        pub(crate) value: bool,
    }

    impl Atomable for SpaceBeforeAtom {
        fn is_match(&self, context: Context, position: usize) -> bool {
            let (sentence, _) = context;

            sentence.index(position).has_space_before() == self.value
        }
    }

    #[derive(Debug, Serialize, Deserialize, Clone)]
    pub struct WordDataAtom {
        /// boxed: inline it would make every atom twice as large
        pub(crate) matcher: Box<WordDataMatcher>,
        pub(crate) case_sensitive: bool,
    }

    impl Atomable for WordDataAtom {
        fn is_match(&self, context: Context, position: usize) -> bool {
            let (sentence, _) = context;
            let tags = &sentence.index(position).word().tags();

            self.matcher
                .is_match(&tags, Some(context), Some(self.case_sensitive))
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct TrueAtom {}

impl Atomable for TrueAtom {
    fn is_match(&self, _context: Context, _position: usize) -> bool {
        true
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct FalseAtom {}

impl Atomable for FalseAtom {
    fn is_match(&self, _context: Context, _position: usize) -> bool {
        false
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AndAtom {
    pub(crate) atoms: Vec<Atom>,
}

impl Atomable for AndAtom {
    fn is_match(&self, context: Context, position: usize) -> bool {
        self.atoms.iter().all(|x| x.is_match(context, position))
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OrAtom {
    pub(crate) atoms: Vec<Atom>,
}

impl Atomable for OrAtom {
    fn is_match(&self, context: Context, position: usize) -> bool {
        self.atoms.iter().any(|x| x.is_match(context, position))
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NotAtom {
    pub(crate) atom: Box<Atom>,
}

impl Atomable for NotAtom {
    fn is_match(&self, context: Context, position: usize) -> bool {
        !self.atom.is_match(context, position)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OffsetAtom {
    pub(crate) atom: Box<Atom>,
    pub(crate) offset: isize,
}

impl Atomable for OffsetAtom {
    fn is_match(&self, context: Context, position: usize) -> bool {
        let (sentence, _) = context;
        let new_position = position as isize + self.offset;

        if new_position < 0 || (new_position as usize) >= sentence.len() {
            false
        } else {
            self.atom.is_match(context, new_position as usize)
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Group {
    pub span: Span,
}

impl Group {
    pub fn new(span: Span) -> Self {
        Group { span }
    }

    pub fn tokens<'a, 't>(
        &'a self,
        sentence: &'t MatchSentence,
    ) -> impl DoubleEndedIterator<Item = &'t Token<'t>> {
        let start = self.span.char().start;
        let end = self.span.char().end;

        sentence.iter().filter(move |x| {
            x.span().char().end > x.span().char().start // special tokens with zero range (e. g. SENT_START) can not be part of groups
                && x.span().char().start >= start
                && x.span().char().end <= end
        })
    }

    pub fn text<'a>(&self, sentence: &'a MatchSentence<'a>) -> &'a str {
        if self.span.char().start >= self.span.char().end {
            return "";
        }

        sentence.slice(self.span.clone())
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct GraphId(pub usize);

impl GraphId {
    /// Returns an iterator from the lower bound (inclusive) to the upper bound (inclusive).
    /// Important: this assumes both ids index into the same graph, otherwise the generated ids
    /// might not be valid!
    pub fn range(lower: &GraphId, upper: &GraphId) -> impl DoubleEndedIterator<Item = GraphId> {
        (lower.0..upper.0 + 1).map(GraphId)
    }
}

#[derive(Debug, Clone)]
pub struct MatchSentence<'t> {
    sentence: &'t Sentence<'t>,
    clock: &'t Clock,
    sent_start: Token<'t>,
}

impl<'t> MatchSentence<'t> {
    pub fn new(sentence: &'t Sentence<'t>) -> Self {
        Self::with_clock(sentence, &ENDLESS)
    }

    /// A rule that is still matching when `clock` runs out gives no more matches.
    pub(crate) fn with_clock(sentence: &'t Sentence<'t>, clock: &'t Clock) -> Self {
        MatchSentence {
            sentence,
            clock,
            sent_start: Token::sent_start().clone().rshift(sentence.span().start()),
        }
    }

    pub(crate) fn clock(&self) -> &'t Clock {
        self.clock
    }

    pub fn sentence(&self) -> &'t Sentence<'t> {
        self.sentence
    }

    pub fn index(&self, index: usize) -> &Token {
        match index {
            0 => &self.sent_start,
            i => &self.sentence.tokens()[i - 1],
        }
    }

    pub fn iter(&'t self) -> impl DoubleEndedIterator<Item = &'t Token> {
        iter::once(&self.sent_start).chain(self.sentence.iter())
    }

    pub fn len(&self) -> usize {
        self.sentence.len() + 1
    }

    pub fn text(&self) -> &str {
        self.sentence.text()
    }

    pub fn slice(&self, span: Span) -> &str {
        let span = span.lshift(self.span().start());
        &self.text()[span.byte().clone()]
    }

    pub fn tagger(&self) -> &'t Tagger {
        self.sentence.tagger()
    }

    pub fn span(&self) -> &Span {
        self.sentence.span()
    }
}

#[derive(Debug, Clone)]
pub struct MatchGraph<'t> {
    groups: Vec<Group>,
    id_to_idx: &'t DefaultHashMap<GraphId, usize>,
    /// index of the first token that matched
    first: Option<usize>,
}

lazy_static! {
    static ref EMPTY_MAP: DefaultHashMap<GraphId, usize> = DefaultHashMap::default();
}

impl<'t> Default for MatchGraph<'t> {
    fn default() -> Self {
        MatchGraph {
            groups: Vec::new(),
            id_to_idx: &(*EMPTY_MAP),
            first: None,
        }
    }
}

impl<'t> MatchGraph<'t> {
    pub fn new(groups: Vec<Group>, id_to_idx: &'t DefaultHashMap<GraphId, usize>) -> Self {
        MatchGraph {
            groups,
            id_to_idx,
            first: None,
        }
    }

    pub fn by_index(&self, index: usize) -> &Group {
        &self.groups[index]
    }

    pub fn by_id(&self, id: GraphId) -> &Group {
        &self.groups[self.get_index(id)]
    }

    pub fn get_index(&self, id: GraphId) -> usize {
        *self
            .id_to_idx
            .get(&id)
            .expect("only valid graph indices exist")
    }

    pub fn find_index(&self, id: GraphId) -> Option<usize> {
        self.id_to_idx.get(&id).copied()
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups[..]
    }

    pub fn fill_empty(&mut self, sentence: &MatchSentence) {
        let mut start = self
            .groups
            .iter()
            .find_map(|x| x.tokens(&sentence).next().map(|token| token.span().start()))
            .expect("graph must contain at least one token");

        let mut end = self
            .groups
            .iter()
            .rev()
            .find_map(|x| {
                x.tokens(&sentence)
                    .next_back()
                    .map(|token| token.span().end())
            })
            .expect("graph must contain at least one token");

        let group_tokens: Vec<_> = self
            .groups
            .iter()
            .map(|x| x.tokens(&sentence).collect::<Vec<_>>())
            .collect::<Vec<_>>();

        for (group, tokens) in self.groups.iter_mut().zip(group_tokens.iter()) {
            if !tokens.is_empty() {
                group.span.set_start(tokens[0].span().start());
                group.span.set_end(tokens[tokens.len() - 1].span().end());
                start = tokens[tokens.len() - 1].span().end();
            } else {
                group.span.set_end(start);
            }
        }

        for (group, tokens) in self.groups.iter_mut().zip(group_tokens.iter()).rev() {
            if !tokens.is_empty() {
                end = tokens[0].span().start();
            } else {
                group.span.set_start(end);
            }
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Part {
    pub atom: Atom,
    pub quantifier: Quantifier,
    pub visible: bool,
    pub unify: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Composition {
    pub(crate) parts: Vec<Part>,
    #[serde(serialize_with = "crate::utils::in_key_order")]
    pub(crate) id_to_idx: DefaultHashMap<GraphId, usize>,
}

impl Composition {
    /// Port of LanguageTool's `AbstractPatternRulePerformer.matchFrom`: elements consume
    /// tokens from left to right and never give one back. `immunized` tokens match nothing.
    pub fn apply<'t>(
        &'t self,
        sentence: &'t MatchSentence,
        start: usize,
        immunized: &[bool],
    ) -> Option<MatchGraph<'t>> {
        // this path is extremely hot: most attempts end at the first element, before
        // a graph has to be allocated
        lazy_static! {
            static ref DEFAULT_GRAPH: MatchGraph<'static> = MatchGraph::default();
        };
        let is_free = |position: usize| !immunized.get(position).copied().unwrap_or(false);

        let first = &self.parts[0];
        if first.quantifier.min > 0
            && !(is_free(start) && first.atom.is_match((sentence, &DEFAULT_GRAPH), start))
        {
            return None;
        }

        let mut graph = MatchGraph::new(
            vec![Group::default(); self.parts.len() + 1],
            &self.id_to_idx,
        );
        let elements: Vec<usize> = (0..self.parts.len()).filter(|i| self.parts[*i].visible).collect();
        let n_optional = elements.iter().filter(|i| self.parts[**i].quantifier.min == 0).count();

        let mut next = start;
        // the gap after the last element that matched, and how far it reaches
        let mut skip: Option<usize> = None;

        for (k, &index) in elements.iter().enumerate() {
            if next >= sentence.len() {
                return None;
            }
            let part = &self.parts[index];
            let remaining = elements.len() - k - 1;
            let reach = skip.map_or(0, |gap| self.parts[gap].quantifier.max);
            let last = (next.saturating_add(reach))
                .min((sentence.len() + n_optional).checked_sub(remaining + 1)?)
                .min(sentence.len() - 1);
            // the exceptions of a gap belong to the element right before this one
            let gap = index.checked_sub(1).filter(|i| !self.parts[*i].visible);

            let mut found = None;
            for position in next..=last {
                if position > next
                    && gap.map_or(false, |gap| {
                        !self.parts[gap].atom.is_match((sentence, &graph), position - 1)
                    })
                {
                    return None;
                }

                let matches = |index: usize, position: usize| {
                    is_free(position)
                        && self.parts[index].atom.is_match((sentence, &graph), position)
                };

                if part.quantifier.min == 0 {
                    let mut is_next = false;
                    for &following in &elements[k + 1..] {
                        is_next = matches(following, position);
                        if is_next || self.parts[following].quantifier.min > 0 {
                            break;
                        }
                    }
                    if is_next {
                        found = Some((position, 0));
                        break;
                    }
                }

                if matches(index, position) {
                    let mut count = 1;
                    while count < part.quantifier.max
                        && position + count + remaining < sentence.len()
                        && matches(index, position + count)
                    {
                        count += 1;
                    }
                    if count < part.quantifier.min {
                        return None;
                    }
                    found = Some((position, count));
                    break;
                }
            }

            let (position, count) = found?;
            if count == 0 {
                continue;
            }

            let mut cover = |index: usize, from: usize, to: usize| {
                let span = &mut graph.groups[index + 1].span;
                span.set_start(sentence.index(from).span().start());
                span.set_end(sentence.index(to).span().end());
            };
            if let Some(gap) = skip.filter(|_| position > next) {
                cover(gap, next, position - 1);
            }
            cover(index, position, position + count - 1);
            graph.first.get_or_insert(position);

            next = position + count;
            skip = Some(index + 1).filter(|i| self.parts.get(*i).map_or(false, |x| !x.visible));
        }

        graph.fill_empty(sentence);
        Some(graph)
    }
}

#[cfg(test)]
mod rt_tests {
    use super::*;

    #[test]
    fn matcher_subtransform_roundtrip() {
        let m_none = Matcher {
            matcher: either::Left(either::Left("x".into())),
            negate: false,
            case_sensitive: true,
            empty_always_false: true,
            sub_transform: None,
        };
        let m_some = Matcher {
            sub_transform: Some(Box::new(SubTransform {
                regex: None,
                replace: Some("y".into()),
                case: Some("startlower".into()),
                form: None,
            })),
            ..m_none.clone()
        };
        let b1 = bincode::serialize(&m_none).unwrap();
        let r1: Matcher = bincode::deserialize(&b1).unwrap();
        assert!(r1.sub_transform.is_none());
        let b2 = bincode::serialize(&m_some).unwrap();
        let r2: Matcher = bincode::deserialize(&b2).unwrap();
        assert!(r2.sub_transform.is_some());
    }

    #[test]
    fn a_mask_answers_like_the_vector_of_flags() {
        for n in [0usize, 1, 63, 64, 65, 130] {
            let flags: Vec<bool> = (0..n).map(|i| i % 3 == 0 || i == 64).collect();
            let written = bincode::serialize(&flags).unwrap();
            let mask: Mask = bincode::deserialize(&written).unwrap();
            assert_eq!((0..n).map(|i| mask.get(i)).collect::<Vec<_>>(), flags, "{}", n);
            assert_eq!(bincode::serialize(&mask).unwrap(), written);
        }
    }

    #[test]
    #[should_panic]
    fn a_mask_has_no_answer_past_its_end() {
        Mask::from(vec![true; 3]).get(3);
    }

    /// One matcher of each shared kind, written as the types before the change.
    fn matchers() -> Vec<u8> {
        let regex = || either::Either::<either::Either<String, GraphId>, _>::Right("a+");
        let matcher = (regex(), false, true, false, None::<u8>);
        let set: DefaultHashSet<u32> = std::iter::once(7).collect();
        let text = (matcher, Some(set));
        let mask = vec![true, false, true];
        bincode::serialize(&(text.clone(), text, mask.clone(), mask)).unwrap()
    }

    #[test]
    fn equal_regexes_masks_and_sets_of_a_load_share_one_allocation() {
        let written = matchers();
        type Loaded = (TextMatcher, TextMatcher, PosMatcher, PosMatcher);
        let loaded: Loaded = load::from_reader(&written[..]).unwrap();
        let regex = |x: &TextMatcher| x.matcher.matcher.clone().right().unwrap();
        let set = |x: &TextMatcher| x.set.clone().unwrap();

        assert!(regex(&loaded.0).shares_with(&regex(&loaded.1)));
        assert!(Arc::ptr_eq(&set(&loaded.0), &set(&loaded.1)));
        assert!(Arc::ptr_eq(&loaded.2.mask.bits, &loaded.3.mask.bits));
        assert_eq!(bincode::serialize(&loaded).unwrap(), written);

        // the tables do not outlive the load
        let again: Loaded = load::from_reader(&written[..]).unwrap();
        assert!(!regex(&loaded.0).shares_with(&regex(&again.0)));
        assert!(!Arc::ptr_eq(&loaded.2.mask.bits, &again.2.mask.bits));
    }
}
