//! A dictionary-based tagger.

use crate::types::*;
use crate::utils::{bytes::Bytes, strings::StringList};
use bimap::BiMap;
use fst::{raw::Output, Map, Streamer};
use log::error;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fmt,
    iter::{once, FusedIterator},
};

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[serde(transparent)]
pub(crate) struct WordIdInt(u32);

#[allow(dead_code)] // used in compile module
impl WordIdInt {
    pub(crate) fn from_value_unchecked(value: u32) -> Self {
        WordIdInt(value)
    }

    pub fn value(&self) -> u32 {
        self.0
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[serde(transparent)]
pub(crate) struct PosIdInt(u16);

impl PosIdInt {
    #[allow(dead_code)] // used in compile module
    pub(crate) fn from_value_unchecked(value: u16) -> Self {
        PosIdInt(value)
    }

    pub fn value(&self) -> u16 {
        self.0
    }
}

/// A potentially identified word. If it is identified as a known word, many optimizations can be applied.
#[derive(Clone, PartialEq)]
pub struct WordId<'t>(pub(crate) Cow<'t, str>, pub(crate) Option<WordIdInt>);

impl<'t> fmt::Debug for WordId<'t> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let id_str = if let Some(id) = self.1 {
            id.0.to_string()
        } else {
            "none".into()
        };

        write!(f, "{:?}<id={}>", self.0, id_str)
    }
}

impl<'t> WordId<'t> {
    pub(crate) fn to_owned_id(&self) -> owned::WordId {
        owned::WordId(self.0.to_string(), self.1)
    }

    pub(crate) fn id(&self) -> &Option<WordIdInt> {
        &self.1
    }

    pub(crate) fn empty() -> Self {
        WordId("".into(), Some(WordIdInt(0)))
    }

    /// Gets the word as string.
    pub fn as_str(&'t self) -> &'t str {
        self.0.as_ref()
    }
}

#[derive(Copy, Clone, PartialEq)]
pub(crate) enum SpecialPos {
    None = 0,
    Unknown = 1,
    SentStart = 2,
    SentEnd = 3,
}

impl SpecialPos {
    pub fn as_str(&self) -> &'static str {
        match &self {
            SpecialPos::None => "",
            SpecialPos::Unknown => "UNKNOWN",
            SpecialPos::SentStart => "SENT_START",
            SpecialPos::SentEnd => "SENT_END",
        }
    }

    #[allow(dead_code)] // used in compile module
    pub fn iter() -> impl Iterator<Item = &'static str> + 'static {
        [
            SpecialPos::None,
            SpecialPos::Unknown,
            SpecialPos::SentStart,
            SpecialPos::SentEnd,
        ]
        .iter()
        .map(|pos| pos.as_str())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum InnerPosId<'t> {
    Normal(&'t str, PosIdInt),
    Special(SpecialPos),
}

/// An identified part-of-speech tag. POS tags are treated as a closed set so every POS tag is identified.
#[derive(Clone, Copy, PartialEq)]
pub struct PosId<'t> {
    inner: InnerPosId<'t>,
}

impl<'t> fmt::Debug for PosId<'t> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}<id={}>", self.as_str(), self.id().0)
    }
}

impl<'t> PosId<'t> {
    pub(crate) fn regular(text: &'t str, id: PosIdInt) -> Self {
        PosId {
            inner: InnerPosId::Normal(text, id),
        }
    }

    pub(crate) fn special(special: SpecialPos) -> Self {
        PosId {
            inner: InnerPosId::Special(special),
        }
    }

    /// Converts this ID to an owned ID.
    pub fn to_owned_id(&self) -> owned::PosId {
        owned::PosId(self.as_str().to_string(), self.id())
    }

    pub(crate) fn id(&self) -> PosIdInt {
        match &self.inner {
            InnerPosId::Normal(_, id) => *id,
            InnerPosId::Special(special) => PosIdInt(*special as u16),
        }
    }

    /// Gets the part-of-speech as string.
    pub fn as_str(&self) -> &'t str {
        match &self.inner {
            InnerPosId::Normal(text, _) => *text,
            InnerPosId::Special(special) => special.as_str(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TaggerLangOptions {
    /// Whether to use a heuristic to split potential compound words.
    pub use_compound_split_heuristic: bool,
    /// Whether to always add tags for a lowercase version of the word when assigning part-of-speech tags.
    pub always_add_lower_tags: bool,
    /// Used part-of-speech tags which are not in the tagger dictionary.
    pub extra_tags: Vec<String>,
    /// Whether to retain the last tag if disambiguation leads to an empty tag.
    /// Language-specific in LT so it has to be an option.
    pub retain_last: bool,
    /// Whether an unknown "FRANCE" is tagged as "France" and an unknown "doin'" as "doing"
    /// (LT's `EnglishTagger`).
    #[serde(default)]
    pub english_fallbacks: bool,
    /// Whether "MIGUEL" is also tagged as "Miguel" and unknown words get tags from their parts:
    /// "claramente", "autoevaluar", "político-social" (LT's `SpanishTagger`).
    #[serde(default)]
    pub spanish_fallbacks: bool,
}

impl Default for TaggerLangOptions {
    fn default() -> Self {
        TaggerLangOptions {
            use_compound_split_heuristic: false,
            always_add_lower_tags: false,
            english_fallbacks: false,
            spanish_fallbacks: false,
            extra_tags: Vec::new(),
            retain_last: false,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct TaggerFields {
    tag_fst: Bytes,
    word_store_fst: Bytes,
    #[serde(serialize_with = "in_id_order")]
    tag_store: BiMap<String, PosIdInt>,
    lang_options: TaggerLangOptions,
    anchors: Vec<String>,
    english_words: StringList,
}

/// A `BiMap` iterates in a random order: by id, a tagger always writes the same bytes.
fn in_id_order<S: serde::Serializer>(
    tags: &BiMap<String, PosIdInt>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut entries: Vec<_> = tags.iter().collect();
    entries.sort_unstable_by_key(|(_, id)| **id);
    serializer.collect_map(entries)
}

impl From<Tagger> for TaggerFields {
    fn from(tagger: Tagger) -> Self {
        // not read back; kept so that the format does not change
        let anchors = tagger
            .word_store
            .iter()
            .step_by(1_000)
            .map(|(_, word)| word)
            .collect();

        TaggerFields {
            tag_fst: tagger.tags.into_fst().into_inner(),
            word_store_fst: tagger.word_store.fst.into_fst().into_inner(),
            tag_store: tagger.tag_store,
            lang_options: tagger.lang_options,
            english_words: tagger.english_words,
            anchors,
        }
    }
}

impl From<TaggerFields> for Tagger {
    fn from(data: TaggerFields) -> Self {
        Tagger {
            tags: Map::new(data.tag_fst).unwrap(),
            tag_store: data.tag_store,
            word_store: WordStore {
                fst: Map::new(data.word_store_fst).unwrap(),
            },
            lang_options: data.lang_options,
            english_words: data.english_words,
        }
    }
}

/// The known words. Ids are the positions in byte order, so the FST maps a word to
/// its id and, walked by value, an id back to its word.
#[derive(Clone)]
pub(crate) struct WordStore {
    fst: Map<Bytes>,
}

impl WordStore {
    /// `words` must be sorted and without duplicates.
    pub(crate) fn from_sorted<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let items = words.into_iter().enumerate().map(|(i, w)| (w, i as u64));
        let fst = Map::from_iter(items).expect("words are sorted and unique");
        WordStore {
            fst: Map::new(fst.into_fst().into_inner().into()).expect("just built"),
        }
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn len(&self) -> usize {
        self.fst.len()
    }

    pub(crate) fn id(&self, word: &str) -> Option<WordIdInt> {
        self.fst.get(word).map(|id| WordIdInt(id as u32))
    }

    pub(crate) fn word(&self, id: WordIdInt) -> Option<String> {
        if id.0 as usize >= self.fst.len() {
            return None;
        }
        let mut word = Vec::new();
        if !self.fst.as_fst().get_key_into(u64::from(id.0), &mut word) {
            return None;
        }
        Some(String::from_utf8(word).expect("word store keys are valid utf-8."))
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn iter(&self) -> impl Iterator<Item = (WordIdInt, String)> + '_ {
        let mut stream = self.fst.stream();
        std::iter::from_fn(move || {
            stream.next().map(|(word, id)| {
                let word = std::str::from_utf8(word).expect("word store keys are valid utf-8.");
                (WordIdInt(id as u32), word.to_string())
            })
        })
    }
}

impl Default for WordStore {
    fn default() -> Self {
        Self::from_sorted(std::iter::empty())
    }
}

/// A word, its lemma and its tag.
pub(crate) type Reading = (WordIdInt, (WordIdInt, PosIdInt));

/// The readings FST: the key is the word followed by the number of the reading, the
/// value holds the lemma id in its upper half and the tag id in its lower bytes.
/// `words[id]` is the word `id`; readings of a word keep their order in `readings`.
fn readings_fst(words: &[&str], mut readings: Vec<Reading>) -> Map<Bytes> {
    // stable
    readings.sort_by_key(|(word, _)| *word);

    let mut items = Vec::with_capacity(readings.len());
    let (mut previous, mut index) = (None, 0u8);
    for (word, (lemma, pos)) in readings {
        index = if previous == Some(word) { index + 1 } else { 0 };
        assert!(index < 255);
        previous = Some(word);

        let key: Vec<u8> = words[word.0 as usize]
            .bytes()
            .chain(once(index))
            .collect();
        items.push((key, u64::from(lemma.0) << 32 | u64::from(pos.0)));
    }
    items.sort_by(|(a, _), (b, _)| a.cmp(b));

    let fst = Map::from_iter(items).expect("keys are sorted and unique");
    Map::new(fst.into_fst().into_inner().into()).expect("just built")
}

/// The `(lemma, tag)` readings of a word, in order.
fn lookup(readings: &Map<Bytes>, word: &str) -> Vec<(WordIdInt, PosIdInt)> {
    let fst = readings.as_fst();
    let mut node = fst.root();
    let mut output = Output::zero();
    for byte in word.bytes() {
        let transition = match node.find_input(byte) {
            Some(i) => node.transition(i),
            None => return Vec::new(),
        };
        output = output.cat(transition.out);
        node = fst.node(transition.addr);
    }

    let mut found = Vec::new();
    for index in 0..u8::MAX {
        let transition = match node.find_input(index) {
            Some(i) => node.transition(i),
            None => break,
        };
        let end = fst.node(transition.addr);
        // not final: the byte belongs to a longer word
        if !end.is_final() {
            break;
        }
        let value = output.cat(transition.out).cat(end.final_output()).value();
        found.push((WordIdInt((value >> 32) as u32), PosIdInt(value as u16)));
    }
    found
}

pub(crate) enum AddLower {
    Always,
    IfEmpty,
    Never,
}

struct RawTagIter<'a> {
    tagger: &'a Tagger,
    readings: std::vec::IntoIter<(WordIdInt, PosIdInt)>,
}

impl<'a> Iterator for RawTagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.readings.next().map(move |(lemma_id, pos_id)| {
            WordData::new(
                WordId(self.tagger.str_for_word_id(lemma_id).into(), Some(lemma_id)),
                self.tagger.id_tag(self.tagger.str_for_pos_id(&pos_id)),
            )
        })
    }
}

impl<'a> FusedIterator for RawTagIter<'a> {}
impl<'a> ExactSizeIterator for RawTagIter<'a> {
    fn len(&self) -> usize {
        self.readings.len()
    }
}

struct StrictTagIter<'a> {
    tag_iter: RawTagIter<'a>,
    lower_tag_iter: Option<RawTagIter<'a>>,
}

impl<'a> Iterator for StrictTagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.tag_iter.next().or_else(|| {
            self.lower_tag_iter
                .as_mut()
                .and_then(|lower_iter| lower_iter.next())
        })
    }
}

impl<'a> FusedIterator for StrictTagIter<'a> {}
impl<'a> ExactSizeIterator for StrictTagIter<'a> {
    fn len(&self) -> usize {
        self.tag_iter.len()
            + self
                .lower_tag_iter
                .as_ref()
                .map_or(0, |lower_iter| lower_iter.len())
    }
}

/// An iterator over [WordData].
pub struct TagIter<'a> {
    tagger: &'a Tagger,
    tag_iter: StrictTagIter<'a>,
    prefix: Option<&'a str>,
}

impl<'a> Iterator for TagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.tag_iter.next().map(|data| {
            let lemma = if let Some(prefix) = &self.prefix {
                self.tagger
                    .id_word(format!("{}{}", prefix, data.lemma().as_str().to_lowercase()).into())
            } else {
                data.lemma().clone()
            };

            WordData::new(lemma, *data.pos())
        })
    }
}

impl<'a> FusedIterator for TagIter<'a> {}
impl<'a> ExactSizeIterator for TagIter<'a> {
    fn len(&self) -> usize {
        self.tag_iter.len()
    }
}

/// The lexical tagger.
/// Created from a dictionary that looks like this:
///
/// ```raw
/// actualize   actualize   VB
/// actualize   actualize   VBP
/// actualized  actualize   VBD
/// actualized  actualize   VBN
/// actualizes  actualize   VBZ
/// actualizing actualize   VBG
/// actually    actually    RB
/// ```
///
/// i.e. one word (left) associated with one or more pairs of lemma (middle) and POS (part-of-speech) tag (right).
/// From this structure, the tagger must be able to look up:
/// 1. lemma and pos by word: all lemmas and POS tags associated with a given word.
///
/// (1) is called extensively (at least once for every word) so it has to be as fast as possible.
///
/// ## Implementation
///
/// The tagger relates texts and IDs in both directions:
/// - A POS bimap: A bimap assigning each POS tag a 16-bit ID. POS tags are a closed set, so there is an entry
/// for every tag in the bimap. This allows e.g. storing a set of IDs of matching tags for a regex instead of actually
/// evaluating it in the matcher logic.
/// - A word FST: assigns each known word a 32-bit ID, its position in byte order. Words are not a closed set, so if an entry in this map
/// does not exist it only means that the word is not known to corylus-grammar. Still, the map can be used for optimizations similar
/// to the POS bimap. The word FST also stores lemmas since there is often a large overlap between known words
/// and known lemmas.
///
/// These two maps can be used to relatively cheaply in terms of memory allow (1) while retaining fast lookup.
///
/// The `tags` FST associates a word with *multiple* pairs of
/// `(lemma_id, pos_id)` where the ID for the lemma is a regular 32-bit Word ID.
/// Both FSTs stay in the mapped file; nothing is expanded at load.
#[derive(Serialize, Deserialize, Clone)]
#[serde(from = "TaggerFields", into = "TaggerFields")]
pub struct Tagger {
    tags: Map<Bytes>,
    pub(crate) tag_store: BiMap<String, PosIdInt>,
    pub(crate) word_store: WordStore,
    pub(crate) lang_options: TaggerLangOptions,
    /// Sorted forms of the English dictionary, for `IsEnglishWordFilter`; empty
    /// for languages whose rules do not use it.
    pub(crate) english_words: StringList,
}

impl Default for Tagger {
    fn default() -> Self {
        Tagger::new(&[], Vec::new(), BiMap::new(), TaggerLangOptions::default())
    }
}

impl Tagger {
    /// `words` must be sorted and without duplicates; a word's id is its position.
    pub(crate) fn new(
        words: &[&str],
        readings: Vec<Reading>,
        tag_store: BiMap<String, PosIdInt>,
        lang_options: TaggerLangOptions,
    ) -> Self {
        Tagger {
            tags: readings_fst(words, readings),
            tag_store,
            word_store: WordStore::from_sorted(words.iter().copied()),
            lang_options,
            english_words: Default::default(),
        }
    }

    /// Whether the English dictionary has the word, as written or in lowercase.
    pub(crate) fn is_english_word(&self, word: &str) -> bool {
        let has = |word: &str| {
            let (mut low, mut high) = (0, self.english_words.len());
            while low < high {
                let mid = (low + high) / 2;
                match self.english_words.get(mid).unwrap_or("").cmp(word) {
                    std::cmp::Ordering::Less => low = mid + 1,
                    std::cmp::Ordering::Greater => high = mid,
                    std::cmp::Ordering::Equal => return true,
                }
            }
            false
        };
        has(word) || has(&word.to_lowercase())
    }

    /// Directly looks up the given word in the `tags` map and returns
    /// corresponding [WordData].
    fn get_raw(&self, word: &str) -> RawTagIter {
        RawTagIter {
            tagger: &self,
            readings: lookup(&self.tags, word).into_iter(),
        }
    }

    #[allow(dead_code)] // used in compile module
    pub(crate) fn lang_options(&self) -> &TaggerLangOptions {
        &self.lang_options
    }

    /// Same as [get_tags] but optionally:
    /// - Adds tags for the lower variant of the word (if `add_lower` is `AddLower::Always`).
    /// - Adds tags for the lower variant of the word if no [WordData] is found otherwise.
    /// (if `add_lower` is `AddLower::IfEmpty`).
    fn get_strict_tags(&self, word: &str, add_lower: AddLower) -> StrictTagIter {
        let tag_iter = self.get_raw(&word);
        let lower_tag_iter = if (matches!(add_lower, AddLower::Always)
            || (matches!(add_lower, AddLower::IfEmpty) && tag_iter.len() == 0))
        {
            let lower = word.to_lowercase();

            if (word != lower)
                && (crate::utils::is_title_case(word) || crate::utils::is_uppercase(word))
            {
                Some(self.get_raw(&lower))
            } else {
                None
            }
        } else {
            None
        };

        StrictTagIter {
            tag_iter,
            lower_tag_iter,
        }
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn tag_store(&self) -> &BiMap<String, PosIdInt> {
        &self.tag_store
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn word_store(&self) -> &WordStore {
        &self.word_store
    }

    /// The (lemma, tag) readings LT's `SpanishTagger` adds to the dictionary's.
    pub(crate) fn spanish_extra_tags(&self, word: &str) -> Vec<(String, String)> {
        let lower = word.to_lowercase();
        let raw = |word: &str| -> Vec<(String, String)> {
            self.get_raw(word)
                .map(|d| (d.lemma().as_str().to_string(), d.pos().as_str().to_string()))
                .collect()
        };
        let is_upper = word != lower && crate::utils::is_uppercase(word);
        let mut known = raw(word);
        if is_upper || crate::utils::is_title_case(word) {
            known.extend(raw(&lower));
        }
        if is_upper {
            let name = crate::utils::apply_to_first(&lower, |c| c.to_uppercase().collect());
            let names: Vec<_> = raw(&name).into_iter().filter(|t| !known.contains(t)).collect();
            if !names.is_empty() {
                return names;
            }
        }
        if !known.is_empty() || (word != lower && !is_upper && !crate::utils::is_title_case(word)) {
            return Vec::new();
        }
        spanish_derived_tags(&lower, raw)
    }

    /// Gets the string associated with a word ID.
    fn str_for_word_id(&self, id: WordIdInt) -> String {
        self.word_store
            .word(id)
            .expect("only valid word ids are created")
    }

    /// Gets the string associated with a POS ID.
    fn str_for_pos_id(&self, id: &PosIdInt) -> &str {
        self.tag_store
            .get_by_right(id)
            .expect("only valid pos ids are created")
    }

    /// Tags the given string representation of a part-of-speech tag.
    /// Part-of-speech tags are treated as a closed set so each valid part-of-speech tag will get a numerical id.
    /// Like [Tagger::id_tag], but the returned [PosId] borrows the tag
    /// string from the tag store so it can be stored in a [Word] created at
    /// runtime. Unknown tags fall back to UNKNOWN like `id_tag`.
    pub(crate) fn id_tag_stored(&self, tag: &str) -> PosId<'_> {
        if let Some(id) = self.tag_store.get_by_left(tag) {
            let stored = self
                .tag_store
                .get_by_right(id)
                .expect("tag store ids are dense");
            PosId::regular(stored, *id)
        } else {
            error!(
                "'{}' not found in tag store, please add it to the `extra_tags`. Using UNKNOWN instead.",
                tag
            );
            let id = self
                .tag_store
                .get_by_left("UNKNOWN")
                .expect("UNKNOWN tag must exist in tag store");
            let stored = self
                .tag_store
                .get_by_right(id)
                .expect("tag store ids are dense");
            PosId::regular(stored, *id)
        }
    }

    pub fn id_tag<'a>(&self, tag: &'a str) -> PosId<'a> {
        PosId::regular(
            tag,
            *self.tag_store.get_by_left(tag).unwrap_or_else(|| {
                error!(
                    "'{}' not found in tag store, please add it to the `extra_tags`. Using UNKNOWN instead.",
                    tag
                );
                self.tag_store.get_by_left("UNKNOWN").expect("UNKNOWN tag must exist in tag store")
            }),
        )
    }

    /// Tags the given text.
    /// Unknown words will not get a numerical id.
    pub fn id_word<'a>(&self, text: Cow<'a, str>) -> WordId<'a> {
        let id = self.word_store.id(text.as_ref());
        WordId(text, id)
    }

    /// Get the tags and lemmas (as [WordData]) for the given word.
    ///
    /// # Arguments
    /// * `word`: The word to lookup data for.
    /// * `add_lower`: Whether to add data for the lowercase variant of the word.
    ///     If `None`, will be set according to the language options.
    /// * `use_compound_split_heuristic`: Whether to use a heuristic to split compound words.
    ///     If `None`, will be set according to the language options.
    /// If true, will attempt to find tags for words which are longer than some cutoff and unknown by looking up tags
    /// for substrings from left to right until tags are found or a minimum length reached.
    pub fn get_tags_with_options<'a>(
        &'a self,
        word: &'a str,
        add_lower: Option<bool>,
        use_compound_split_heuristic: Option<bool>,
    ) -> TagIter<'a> {
        let add_lower = add_lower.unwrap_or(self.lang_options.always_add_lower_tags);
        let use_compound_split_heuristic =
            use_compound_split_heuristic.unwrap_or(self.lang_options.use_compound_split_heuristic);

        let mut tags = TagIter {
            tagger: &self,
            tag_iter: self.get_strict_tags(
                word,
                if add_lower {
                    AddLower::Always
                } else {
                    AddLower::IfEmpty
                },
            ),
            prefix: None,
        };

        if self.lang_options.english_fallbacks && tags.len() == 0 {
            if crate::utils::is_uppercase(word) {
                let name = crate::utils::apply_to_first(&word.to_lowercase(), |c| {
                    c.to_uppercase().collect()
                });
                tags.tag_iter = self.get_strict_tags(&name, AddLower::Never);
            }
            if tags.len() == 0 && word.to_lowercase().ends_with("in'") {
                let gerund = format!("{}g", &word[..word.len() - 1]);
                tags.tag_iter = self.get_strict_tags(&gerund, AddLower::Always);
            }
        }

        // compound splitting heuristic, seems to work reasonably well
        if use_compound_split_heuristic && tags.len() == 0 {
            let n_chars = word.chars().count() as isize;

            if n_chars >= 7 {
                let indices = word
                    .char_indices()
                    .take(std::cmp::max(n_chars - 4, 0) as usize)
                    .skip(1)
                    .map(|x| x.0);
                // the word always has at least one char if the above condition is satisfied
                // but semantically this is false if no char exists
                let starts_with_uppercase = word.chars().next().map_or(false, |x| x.is_uppercase());

                for i in indices {
                    let next = if starts_with_uppercase {
                        crate::utils::apply_to_first(&word[i..], |c| c.to_uppercase().collect())
                    } else {
                        word[i..].to_string()
                    };

                    let next_tags = self.get_strict_tags(
                        &next,
                        if add_lower {
                            AddLower::Always
                        } else {
                            AddLower::Never
                        },
                    );

                    if next_tags.len() != 0 {
                        tags = TagIter {
                            tagger: &self,
                            tag_iter: next_tags,
                            prefix: Some(&word[..i]),
                        };
                        break;
                    }
                }
            }
        }

        tags
    }

    /// Get the tags and lemmas (as [WordData][crate::types::WordData]) for the given word
    /// using the default options of the tagger.
    ///
    /// # Arguments
    /// * `word`: The word to lookup data for.
    pub fn get_tags<'a>(&'a self, word: &'a str) -> TagIter<'a> {
        self.get_tags_with_options(word, None, None)
    }
}

/// Port of `SpanishTagger.additionalTags`: tags for an unknown lowercase word from its parts.
fn spanish_derived_tags(
    word: &str,
    raw: impl Fn(&str) -> Vec<(String, String)>,
) -> Vec<(String, String)> {
    let adjective = |tag: &str| tag.starts_with("AQ") && tag.len() > 2;
    let feminine_singular = |tag: &str| {
        let t = tag.as_bytes();
        tag == "VMP00SF"
            || (t.len() == 6
                && t[0] == b'A'
                && matches!(t[1], b'Q' | b'O')
                && matches!(t[3], b'F' | b'C')
                && t[4] == b'S')
    };
    let masculine_singular = |tag: &str| {
        tag.len() == 6 && tag.starts_with("AQ") && matches!(&tag[3..5], "MS" | "CS" | "MN")
    };
    let prefixed = |prefix: &str, rest: &str, wanted: &dyn Fn(&str) -> bool| {
        raw(rest)
            .into_iter()
            .filter(|(_, tag)| wanted(tag))
            .map(|(lemma, tag)| (format!("{}{}", prefix, lemma), tag))
            .collect::<Vec<_>>()
    };
    let verb = |tag: &str| tag.starts_with('V') && tag.len() > 1;

    if let Some(stem) = word.strip_suffix("mente").filter(|stem| !stem.is_empty()) {
        if raw(stem).iter().any(|(_, tag)| feminine_singular(tag)) {
            return vec![(word.to_string(), "RG".to_string())];
        }
    }
    if let Some(rest) = word.strip_prefix("auto") {
        let long = rest.chars().count() >= 4;
        if long && !rest.starts_with('r') {
            return prefixed("auto", rest, &verb);
        }
        // "autorregular": the verb is "regular", its r is written twice
        if long && rest.starts_with("rr") && rest.chars().count() >= 5 {
            return prefixed("autor", &rest[1..], &verb);
        }
    }
    if let Some(rest) = word.strip_prefix("super") {
        let vowels: Vec<usize> = rest
            .chars()
            .enumerate()
            .filter(|(_, c)| "aeiouàéèíòóïü".contains(*c))
            .map(|(i, _)| i)
            .collect();
        // two vowels with something between them
        if vowels.last().zip(vowels.first()).map_or(false, |(last, first)| last - first > 1) {
            return prefixed("super", rest, &|tag| {
                tag.starts_with("AQ")
                    || (tag.starts_with('V') && tag.chars().nth(2) == Some('P'))
            });
        }
    }
    if let Some((prefix, rest)) = word.rsplit_once('-') {
        let excluded = ["anti", "pre", "ex", "pro", "afro", "ultra", "super", "súper"];
        if !excluded.contains(&prefix) && raw(prefix).iter().any(|(_, tag)| masculine_singular(tag))
        {
            let mut tags = prefixed(&format!("{}-", prefix), rest, &adjective);
            tags.truncate(1);
            return tags;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: [&str; 6] = ["", "a", "ab", "casa", "casar", "árbol"];

    fn tagger() -> Tagger {
        let tag_store = ["", "UNKNOWN", "SENT_START", "SENT_END", "N", "V"]
            .iter()
            .enumerate()
            .map(|(i, x)| (x.to_string(), PosIdInt(i as u16)))
            .collect();
        let reading = |word, lemma, pos| (WordIdInt(word), (WordIdInt(lemma), PosIdInt(pos)));
        // "casa": the second lemma sorts before the first, the order is the dictionary's
        let readings = vec![
            reading(1, 2, 4),
            reading(3, 4, 5),
            reading(3, 3, 4),
            reading(3, 0, 4),
            reading(5, 5, 4),
        ];
        Tagger::new(&WORDS, readings, tag_store, TaggerLangOptions::default())
    }

    fn readings<'a>(tagger: &'a Tagger, word: &'a str) -> Vec<(String, String, u32)> {
        tagger
            .get_raw(word)
            .map(|d| {
                let id = d.lemma().id().unwrap().value();
                (d.lemma().as_str().to_string(), d.pos().as_str().to_string(), id)
            })
            .collect()
    }

    fn reading(lemma: &str, pos: &str, id: u32) -> (String, String, u32) {
        (lemma.to_string(), pos.to_string(), id)
    }

    #[test]
    fn readings_keep_the_dictionary_order() {
        let tagger = tagger();
        assert_eq!(
            readings(&tagger, "casa"),
            vec![reading("casar", "V", 4), reading("casa", "N", 3), reading("", "N", 0)]
        );
        assert_eq!(tagger.get_raw("casa").len(), 3);
        assert_eq!(readings(&tagger, "a"), vec![reading("ab", "N", 2)]);
        assert_eq!(readings(&tagger, "árbol"), vec![reading("árbol", "N", 5)]);
    }

    #[test]
    fn unknown_and_untagged_words_have_no_readings() {
        let tagger = tagger();
        for word in ["", "ab", "cas", "casas", "zzz", "a\u{0}"] {
            assert_eq!(readings(&tagger, word), vec![], "{:?}", word);
        }
    }

    #[test]
    fn ids_and_words_agree() {
        let tagger = tagger();
        let store = tagger.word_store();
        assert_eq!(store.len(), WORDS.len());
        for (i, word) in WORDS.iter().enumerate() {
            let id = WordIdInt(i as u32);
            assert_eq!(store.id(word), Some(id));
            assert_eq!(store.word(id).as_deref(), Some(*word));
        }
        let listed: Vec<_> = store.iter().map(|(_, word)| word).collect();
        assert_eq!(listed, WORDS);
        assert_eq!(store.word(WordIdInt(WORDS.len() as u32)), None);
        assert_eq!(store.id("zzz"), None);
    }

    #[test]
    fn serializes_to_the_same_bytes_after_reading_them() {
        let written = bincode::serialize(&tagger()).unwrap();
        let read: Tagger = bincode::deserialize(&written).unwrap();
        assert_eq!(readings(&read, "casa"), readings(&tagger(), "casa"));
        assert_eq!(bincode::serialize(&read).unwrap(), written);
    }
}
