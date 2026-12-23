//! Checks if the input text contains multi-token phrases from a finite list (might contain e. g. city names) and assigns lemmas and part-of-speech tags accordingly.

use crate::{types::*, utils::strings::StringList};
use serde::{de::SeqAccess, de::Visitor, Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A phrase as it is written in a text and the data its tokens get.
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Multiword {
    pub(crate) surface: String,
    pub(crate) lemma: String,
    pub(crate) first_pos: owned::PosId,
    /// The tag of every token but the first.
    pub(crate) next_pos: owned::PosId,
}

/// The phrase list: texts in shared buffers and each distinct tag once, instead of
/// four allocations per phrase. Serializes exactly like `Vec<Multiword>`.
#[derive(Default, Clone)]
pub(crate) struct Phrases {
    surfaces: StringList,
    lemmas: StringList,
    tags: Vec<owned::PosId>,
    /// `[first_pos, next_pos]` of each phrase, as positions in `tags`
    pos: Vec<[u32; 2]>,
}

impl Phrases {
    fn push(&mut self, phrase: Multiword, seen: &mut DefaultHashMap<owned::PosId, u32>) {
        self.surfaces.push(&phrase.surface);
        self.lemmas.push(&phrase.lemma);
        let tags = &mut self.tags;
        let mut id = |tag: owned::PosId| {
            *seen.entry(tag).or_insert_with_key(|tag| {
                tags.push(tag.clone());
                tags.len() as u32 - 1
            })
        };
        let pos = [id(phrase.first_pos), id(phrase.next_pos)];
        self.pos.push(pos);
    }

    fn surfaces(&self) -> impl Iterator<Item = &str> {
        (0..self.pos.len()).map(move |i| self.surfaces.get(i).unwrap_or_default())
    }

    fn lemma(&self, index: usize) -> &str {
        self.lemmas.get(index).unwrap_or_default()
    }

    fn first_pos(&self, index: usize) -> &owned::PosId {
        &self.tags[self.pos[index][0] as usize]
    }

    fn next_pos(&self, index: usize) -> &owned::PosId {
        &self.tags[self.pos[index][1] as usize]
    }

    fn shrink(&mut self) {
        self.surfaces.shrink_to_fit();
        self.lemmas.shrink_to_fit();
        self.tags.shrink_to_fit();
        self.pos.shrink_to_fit();
    }
}

impl std::iter::FromIterator<Multiword> for Phrases {
    fn from_iter<I: IntoIterator<Item = Multiword>>(iter: I) -> Self {
        let mut phrases = Phrases::default();
        let mut seen = DefaultHashMap::new();
        for phrase in iter {
            phrases.push(phrase, &mut seen);
        }
        phrases.shrink();
        phrases
    }
}

impl Serialize for Phrases {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // the fields of [Multiword], borrowed
        #[derive(Serialize)]
        struct Entry<'a>(&'a str, &'a str, &'a owned::PosId, &'a owned::PosId);
        serializer.collect_seq(
            self.surfaces()
                .enumerate()
                .map(|(i, surface)| Entry(surface, self.lemma(i), self.first_pos(i), self.next_pos(i))),
        )
    }
}

impl<'de> Deserialize<'de> for Phrases {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PhrasesVisitor;

        impl<'de> Visitor<'de> for PhrasesVisitor {
            type Value = Phrases;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list of phrases")
            }

            // one entry at a time: the whole `Vec<Multiword>` is never in memory
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Phrases, A::Error> {
                let mut phrases = Phrases::default();
                let mut seen = DefaultHashMap::new();
                while let Some(phrase) = seq.next_element()? {
                    phrases.push(phrase, &mut seen);
                }
                phrases.shrink();
                Ok(phrases)
            }
        }

        deserializer.deserialize_seq(PhrasesVisitor)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct MultiwordTaggerFields {
    pub(crate) multiwords: Phrases,
    pub(crate) replace_tags: bool,
    pub(crate) unspelled: StringList,
    pub(crate) unspell_multiwords: bool,
}

impl From<MultiwordTaggerFields> for MultiwordTagger {
    fn from(data: MultiwordTaggerFields) -> Self {
        let unspelled_matcher = PhraseSet::new(
            (0..data.unspelled.len()).map(|i| data.unspelled.get(i).unwrap_or_default()),
        );
        MultiwordTagger {
            matcher: PhraseSet::new(data.multiwords.surfaces()),
            multiwords: data.multiwords,
            replace_tags: data.replace_tags,
            unspelled_matcher,
            unspelled: data.unspelled,
            unspell_multiwords: data.unspell_multiwords,
        }
    }
}

/// An FST from each phrase to the index of its first entry.
#[derive(Clone)]
struct PhraseSet(fst::Map<Vec<u8>>);

impl PhraseSet {
    fn new<'a>(phrases: impl Iterator<Item = &'a str>) -> Self {
        let mut keys: Vec<(&str, u64)> = phrases.zip(0..).collect();
        keys.sort_unstable();
        keys.dedup_by(|a, b| a.0 == b.0);

        let mut builder = fst::MapBuilder::memory();
        builder
            .extend_iter(keys)
            .expect("keys are sorted and unique");
        let mut bytes = builder.into_inner().expect("memory writes do not fail");
        bytes.shrink_to_fit();
        PhraseSet(fst::Map::new(bytes).expect("just built"))
    }

    /// `(first token, last token, phrase index)` of every phrase that starts and ends
    /// on token limits, overlapping ones included.
    fn matches(
        &self,
        text: &str,
        starts: &[(usize, usize)],
        ends: &DefaultHashMap<usize, usize>,
    ) -> Vec<(usize, usize, usize)> {
        let fst = self.0.as_fst();
        let mut found = Vec::new();

        for &(offset, start) in starts {
            let mut node = fst.root();
            let mut output = fst::raw::Output::zero();
            for (length, byte) in text.as_bytes()[offset..].iter().enumerate() {
                let transition = match node.find_input(*byte) {
                    Some(i) => node.transition(i),
                    None => break,
                };
                output = output.cat(transition.out);
                node = fst.node(transition.addr);
                if node.is_final() {
                    if let Some(&end) = ends.get(&(offset + length + 1)) {
                        let index = output.cat(node.final_output()).value() as usize;
                        found.push((start, end, index));
                    }
                }
            }
        }

        found
    }
}

/// A tagger which tags consecutive tokens depending on if they are contained in a list of phrases.
///
/// They key difference to the [Tagger][crate::tokenizer::tag::Tagger] is that this tagger looks at sequences of tokens
/// instead of at one token at a time.
#[derive(Deserialize, Serialize, Clone)]
#[serde(from = "MultiwordTaggerFields")]
pub struct MultiwordTagger {
    #[serde(skip)]
    matcher: PhraseSet,
    multiwords: Phrases,
    /// Whether the phrase's tag replaces those of its tokens (LT's `setRemovePreviousTags`).
    replace_tags: bool,
    #[serde(skip)]
    unspelled_matcher: PhraseSet,
    /// Phrases that get no tag and are not spell-checked.
    unspelled: StringList,
    /// Whether the tagged phrases are not spell-checked either (English; other
    /// spellers already skip tagged words).
    unspell_multiwords: bool,
}

impl MultiwordTagger {
    /// Populates the `.multiword_data` field of the passed tokens by checking if any known phrases are contained.
    pub fn apply<'t>(&'t self, sentence: &mut IncompleteSentence<'t>) {
        let tagger = sentence.tagger();

        // (byte offset, token) of each token, in order
        let mut start_indices = Vec::new();
        let mut end_indices = DefaultHashMap::new();
        // spaced as in the text, so "D'Hondt" matches though it is three tokens
        let mut joined = String::new();
        for (i, x) in sentence.iter().enumerate() {
            if i > 0 && x.has_space_before() {
                joined.push(' ');
            }
            start_indices.push((joined.len(), i));
            joined.push_str(x.word().as_str());
            end_indices.insert(joined.len(), i);
        }

        // only whole-token matches count: a hit inside a word ("New" in "Newton") must
        // not hide the phrase that overlaps it. The longest phrase from the left wins.
        let mut matches = self
            .matcher
            .matches(&joined, &start_indices, &end_indices);
        matches.sort_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));

        let mut next_free = 0;
        for (start, end, pattern) in matches {
            if start >= next_free {
                next_free = end + 1;
                let (first_pos, next_pos) = (
                    self.multiwords.first_pos(pattern),
                    self.multiwords.next_pos(pattern),
                );
                // end index is inclusive
                for (i, token) in (start..=end).zip(sentence.iter_mut().skip(start)) {
                    let pos = if i == start {
                        first_pos
                    } else {
                        next_pos
                    };
                    let mut data = WordData::new(
                        tagger.id_word(self.multiwords.lemma(pattern).into()),
                        pos.as_ref_id(),
                    );
                    // LT's low-priority tag: a single name only gets it if it has no other
                    let has_tags =
                        token.word().tags().iter().any(|x| !x.pos().as_str().is_empty());
                    if start == end && has_tags && pos.as_ref_id().as_str() == "NPCN000" {
                        continue;
                    }
                    if !self.replace_tags {
                        data.freeze();
                    } else if start != end {
                        token.word_mut().clear();
                    }

                    token.word_mut().push(data);
                    if self.unspell_multiwords {
                        token.chunks_mut().push("_ignore_spelling".to_string());
                    }
                }
            }
        }

        let unspelled = self
            .unspelled_matcher
            .matches(&joined, &start_indices, &end_indices);
        for (start, end, _) in unspelled {
            for token in sentence.iter_mut().skip(start).take(end + 1 - start) {
                token.chunks_mut().push("_ignore_spelling".to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tokenizer::tag::PosIdInt, Tokenizer};

    fn phrase(surface: &str, lemma: &str) -> Multiword {
        let pos = owned::PosId("NP".to_string(), PosIdInt::from_value_unchecked(0));
        Multiword {
            surface: surface.to_string(),
            lemma: lemma.to_string(),
            first_pos: pos.clone(),
            next_pos: pos,
        }
    }

    fn fields(phrases: &[(&str, &str)], unspelled: &[&str]) -> MultiwordTaggerFields {
        MultiwordTaggerFields {
            multiwords: phrases.iter().map(|(s, l)| phrase(s, l)).collect(),
            replace_tags: true,
            unspelled: unspelled.iter().map(|x| x.to_string()).collect(),
            unspell_multiwords: false,
        }
    }

    /// (word, lemmas, ignored by the speller) per token.
    fn tag(fields: MultiwordTaggerFields, text: &str) -> Vec<(String, Vec<String>, bool)> {
        let tokenizer = Tokenizer {
            multiword_tagger: Some(fields.into()),
            ..Tokenizer::default()
        };
        let sentence = tokenizer.tokenize(text).unwrap();
        sentence
            .iter()
            .map(|token| {
                let lemmas = token.word().tags().iter().map(|x| x.lemma().as_str().to_string());
                let ignored = token.chunks().iter().any(|x| x == "_ignore_spelling");
                (token.word().as_str().to_string(), lemmas.collect(), ignored)
            })
            .collect()
    }

    fn lemmas(fields: MultiwordTaggerFields, text: &str) -> Vec<Vec<String>> {
        tag(fields, text).into_iter().map(|x| x.1).collect()
    }

    #[test]
    fn a_longer_phrase_wins_over_a_shorter_one() {
        let f = fields(&[("New York", "short"), ("New York City", "long")], &[]);
        assert_eq!(lemmas(f, "New York City"), vec![vec!["long"]; 3]);
    }

    #[test]
    fn a_hit_inside_a_word_does_not_count() {
        let f = fields(&[("New", "new"), ("Newton Abbot", "town")], &[]);
        assert_eq!(lemmas(f, "Newton Abbot"), vec![vec!["town"]; 2]);
        let f = fields(&[("New York", "city")], &[]);
        assert_eq!(lemmas(f, "New Yorkshire"), vec![Vec::<String>::new(); 2]);
    }

    #[test]
    fn of_two_overlapping_phrases_the_left_one_wins() {
        let f = fields(&[("a b", "left"), ("b c", "right")], &[]);
        assert_eq!(lemmas(f, "a b c"), vec![vec!["left"], vec!["left"], vec![]]);
    }

    #[test]
    fn a_repeated_phrase_keeps_its_first_entry() {
        let f = fields(&[("a b", "first"), ("c", "c"), ("a b", "second")], &[]);
        assert_eq!(lemmas(f, "a b"), vec![vec!["first"]; 2]);
    }

    #[test]
    fn unspelled_phrases_are_not_spell_checked() {
        let f = fields(&[], &["D'Hondt", "et al"]);
        let ignored: Vec<_> = tag(f, "D'Hondt et al etc").into_iter().map(|x| x.2).collect();
        assert_eq!(ignored.len(), 6);
        assert_eq!(ignored, [true, true, true, true, true, false]);
    }

    #[test]
    fn serializes_as_the_lists_it_was_read_from() {
        let data = fields(&[("a b", "first"), ("a b", "second")], &["x y", ""]);
        let strings = |x: &[&str]| x.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let expected = bincode::serialize(&(
            vec![phrase("a b", "first"), phrase("a b", "second")],
            true,
            strings(&["x y", ""]),
            false,
        ))
        .unwrap();
        assert_eq!(bincode::serialize(&data).unwrap(), expected);
        let tagger: MultiwordTagger = bincode::deserialize(&expected).unwrap();
        assert_eq!(bincode::serialize(&tagger).unwrap(), expected);
    }
}
