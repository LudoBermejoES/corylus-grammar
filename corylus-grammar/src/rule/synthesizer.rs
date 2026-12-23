//! A morphological synthesizer: looks up inflected forms of a lemma for a
//! part-of-speech tag. Mirrors the behavior of LanguageTool's
//! `BaseSynthesizer` / `ManualSynthesizer` (Morfologik-based lookup with
//! manual additions and removals).
//!
//! Storage is compact: a single FST maps `lemma|POS` keys to rows of interned
//! form strings, so multi-million-entry dictionaries (Portuguese has ~17M)
//! stay at a size comparable to the original Morfologik FST.

use crate::utils::{bytes::Bytes, strings::StringList};
use crate::utils::regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Language-specific behavior of the synthesizer,
/// mirroring overrides of `BaseSynthesizer` subclasses in LanguageTool.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SynthesizerKind {
    Default,
    /// EnglishSynthesizer: synthesized forms starting with an apostrophe
    /// ("'d", "'ve", "'s"...) and a small fixed exception list are removed
    /// from the results (`EnglishSynthesizer.isException`).
    English,
}

impl Default for SynthesizerKind {
    fn default() -> Self {
        SynthesizerKind::Default
    }
}

/// The rows of several forms, in one vector. Serializes exactly like `Vec<Vec<u32>>`.
#[derive(Debug, Clone, Default)]
struct Rows {
    forms: Vec<u32>,
    ends: Vec<u32>,
}

impl Rows {
    fn push(&mut self, row: &[u32]) {
        self.forms.extend_from_slice(row);
        assert!(self.forms.len() <= u32::MAX as usize, "too many forms");
        self.ends.push(self.forms.len() as u32);
    }

    fn get(&self, index: usize) -> &[u32] {
        let start = index.checked_sub(1).map_or(0, |i| self.ends[i]);
        &self.forms[start as usize..self.ends[index] as usize]
    }

    fn shrink_to_fit(&mut self) {
        self.forms.shrink_to_fit();
        self.ends.shrink_to_fit();
    }
}

impl<R: AsRef<[u32]>> std::iter::FromIterator<R> for Rows {
    fn from_iter<I: IntoIterator<Item = R>>(iter: I) -> Self {
        let mut rows = Rows::default();
        for row in iter {
            rows.push(row.as_ref());
        }
        rows.shrink_to_fit();
        rows
    }
}

impl Serialize for Rows {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq((0..self.ends.len()).map(|i| self.get(i)))
    }
}

impl<'de> Deserialize<'de> for Rows {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowsVisitor;

        impl<'de> serde::de::Visitor<'de> for RowsVisitor {
            type Value = Rows;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list of rows")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Rows, A::Error> {
                let mut rows = Rows::default();
                while let Some(row) = seq.next_element::<Vec<u32>>()? {
                    rows.push(&row);
                }
                rows.shrink_to_fit();
                Ok(rows)
            }
        }

        deserializer.deserialize_seq(RowsVisitor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Synthesizer {
    /// Serialized `fst::Map` mapping `lemma|POS` (sorted) to a value:
    /// * even values (>= 2) encode a single form: `(value - 2) / 2` into `strings`
    /// * odd values encode an extended row: `(value - 1) / 2` into `rows`
    map_bytes: Bytes,
    /// Extended rows (keys with more than one form): row index -> form string indices.
    rows: Rows,
    /// Interned form strings.
    strings: StringList,
    /// (lemma, pos tag) -> manually added forms (`added.txt`)
    manual: BTreeMap<(String, String), Vec<String>>,
    /// (lemma, pos tag) -> forms to remove (`removed.txt`, `do-not-synthesize.txt`)
    removed: BTreeMap<(String, String), Vec<String>>,
    kind: SynthesizerKind,
}

impl Synthesizer {
    fn string(&self, index: usize) -> String {
        self.strings.get(index).expect("indices come from this table").to_string()
    }

    pub(crate) fn new(kind: SynthesizerKind) -> Self {
        Synthesizer {
            map_bytes: Bytes::default(),
            rows: Rows::default(),
            strings: StringList::default(),
            manual: BTreeMap::new(),
            removed: BTreeMap::new(),
            kind,
        }
    }

    pub(crate) fn kind(&self) -> SynthesizerKind {
        self.kind
    }

    pub(crate) fn insert_manual(&mut self, lemma: String, pos: String, form: String) {
        self.manual.entry((lemma, pos)).or_default().push(form);
    }

    pub(crate) fn insert_removed(&mut self, lemma: String, pos: String, form: String) {
        self.removed.entry((lemma, pos)).or_default().push(form);
    }

    fn map(&self) -> fst::Map<&[u8]> {
        fst::Map::new(&self.map_bytes[..]).expect("synthesizer FST must be valid")
    }

    fn value_forms(&self, value: u64) -> Vec<String> {
        if value % 2 == 0 {
            // single form encoded directly in the value
            vec![self.string(((value - 2) / 2) as usize)]
        } else {
            // extended row
            self.rows
                .get(((value - 1) / 2) as usize)
                .iter()
                .map(|i| self.string(*i as usize))
                .collect()
        }
    }

    /// Lookup all inflected forms of `lemma` with POS tag `pos`.
    /// Mirrors `BaseSynthesizer.lookup`.
    pub fn lookup(&self, lemma: &str, pos: &str) -> Vec<String> {
        let mut results = Vec::new();

        let key = format!("{}|{}", lemma, pos);
        if !self.map_bytes.is_empty() {
            if let Some(value) = self.map().get(&key) {
                results = self.value_forms(value);
            }
        }

        if let Some(manual_forms) = self.manual.get(&(lemma.to_string(), pos.to_string())) {
            results.extend(manual_forms.iter().cloned());
        }

        if let Some(remove_forms) = self.removed.get(&(lemma.to_string(), pos.to_string())) {
            results.retain(|x| !remove_forms.contains(x));
        }

        if self.kind == SynthesizerKind::English {
            results.retain(|x| !is_english_exception(x));
        }

        results
    }

    /// Get all inflected forms of `lemma` where the POS tag matches `pos_regex`
    /// (compiled for a full match, mirroring Java's `Pattern.matches()`).
    /// Mirrors `BaseSynthesizer.synthesize(token, posTag, true)`.
    /// The returned forms are deduplicated and sorted, like LanguageTool's TreeSet behavior.
    pub fn synthesize_regex(&self, lemma: &str, pos_regex: &Regex) -> Vec<String> {
        self.synthesize_regex_base(lemma, pos_regex)
    }

    fn synthesize_regex_base(&self, lemma: &str, pos_regex: &Regex) -> Vec<String> {
        use fst::{IntoStreamer, Streamer};

        let mut results = Vec::new();

        // stream all keys with the prefix "lemma|"
        let prefix = format!("{}|", lemma);
        let map = self.map();
        let mut stream = map
            .range()
            .ge(prefix.as_bytes())
            .into_stream();

        while let Some((key, row)) = stream.next() {
            let key = String::from_utf8_lossy(key);
            if !key.starts_with(&prefix) {
                break;
            }

            let pos = &key[prefix.len()..];
            if pos_regex.is_match(pos) {
                results.extend(self.value_forms(row));
            }
        }

        for ((m_lemma, m_pos), forms) in self.manual.iter() {
            if m_lemma == lemma && pos_regex.is_match(m_pos) {
                results.extend(forms.iter().cloned());
            }
        }

        for ((r_lemma, r_pos), forms) in self.removed.iter() {
            if r_lemma == lemma && pos_regex.is_match(r_pos) {
                results.retain(|x| !forms.contains(x));
            }
        }

        if self.kind == SynthesizerKind::English {
            results.retain(|x| !is_english_exception(x));
        }

        results.sort();
        results.dedup();
        results
    }

    /// Mirrors `BaseSynthesizer.getTargetPosTag`: by default, the last of the
    /// matched POS tags is returned.
    pub fn get_target_pos_tag(&self, pos_tags: &[&str], target_pos_tag: &str) -> String {
        if pos_tags.is_empty() {
            return target_pos_tag.to_string();
        }
        // return the last one to keep the previous results
        pos_tags[pos_tags.len() - 1].to_string()
    }

    /// Mirrors `BaseSynthesizer.getPosTagCorrection`.
    pub fn pos_tag_correction(&self, pos_tag: String) -> String {
        match self.kind {
            SynthesizerKind::Default
            | SynthesizerKind::English => pos_tag,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.map_bytes.is_empty()
    }
}

#[cfg(feature = "compile")]
mod build {
    use super::*;

    /// Builds a synthesizer from the build directory dumps:
    /// * `synth.dump`: lines of `lemma|POS<TAB>form`, **sorted by key**
    /// * manual lists: lines of `form<TAB>lemma<TAB>POS`
    ///
    /// Missing files are simply skipped.
    pub(crate) fn from_dumps(
        synth_dump: &std::path::Path,
        manual: &[std::path::PathBuf],
        kind: SynthesizerKind,
    ) -> Synthesizer {
        use std::collections::HashMap;
        use std::io::{BufRead, BufReader};

        let mut synthesizer = Synthesizer::new(kind);

        // interned strings
        let mut string_ids: HashMap<String, u32> = HashMap::new();

        // build the FST streaming over the sorted dump
        if let Ok(file) = std::fs::File::open(synth_dump) {
            let reader = BufReader::new(file);

            let mut map_builder = fst::MapBuilder::memory();
            let mut rows: Vec<Vec<u32>> = Vec::new();
            let mut strings: Vec<String> = Vec::new();
            // consecutive identical keys are merged (multi-form rows are rare)
            let mut current_key: Option<(String, Vec<u32>)> = None;

            macro_rules! flush_current {
                () => {
                    if let Some((key, form_ids)) = current_key.take() {
                        let value = if form_ids.len() == 1 {
                            // encode the single form directly in the FST value
                            form_ids[0] as u64 * 2 + 2
                        } else {
                            rows.push(form_ids.clone());
                            // odd values mark an extended row
                            rows.len() as u64 * 2 - 1
                        };
                        map_builder
                            .insert(key.as_str(), value)
                            .expect("keys must be sorted");
                    }
                };
            }

            for line in reader.lines() {
                let line = match line {
                    Ok(line) => line,
                    Err(_) => continue,
                };
                if line.is_empty() {
                    continue;
                }

                let mut parts = line.splitn(2, '\t');
                let key = parts.next().unwrap_or("");
                let form = match parts.next() {
                    Some(form) => form,
                    None => continue,
                };
                if key.is_empty() || !key.contains('|') {
                    continue;
                }

                let form_id = match string_ids.get(form) {
                    Some(id) => *id,
                    None => {
                        let id = strings.len() as u32;
                        strings.push(form.to_string());
                        string_ids.insert(form.to_string(), id);
                        id
                    }
                };

                match &mut current_key {
                    Some((current, form_ids)) if current == key => {
                        form_ids.push(form_id);
                    }
                    _ => {
                        flush_current!();
                        current_key = Some((key.to_string(), vec![form_id]));
                    }
                }
            }
            flush_current!();

            log::info!(
                "Synthesizer FST: {} extended rows, {} forms",
                rows.len(),
                strings.len()
            );

            synthesizer.map_bytes = map_builder
                .into_inner()
                .expect("FST must be buildable")
                .into();
            synthesizer.rows = rows.iter().collect();
            synthesizer.strings = strings.into_iter().collect();
        }

        for path in manual {
            if let Ok(content) = std::fs::read_to_string(path) {
                for line in content.lines() {
                    let line = line.trim_start();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }

                    let mut parts = line.split('\t');
                    let form = parts.next().unwrap_or("").to_string();
                    let lemma = parts.next().unwrap_or("").to_string();
                    let pos = parts.next().unwrap_or("").to_string();

                    if form.is_empty() || lemma.is_empty() || pos.is_empty() {
                        continue;
                    }

                    if path.file_name().map_or(false, |x| x == "removed.txt")
                        || path
                            .file_name()
                            .map_or(false, |x| x == "do-not-synthesize.txt")
                    {
                        synthesizer.insert_removed(lemma, pos, form);
                    } else {
                        synthesizer.insert_manual(lemma, pos, form);
                    }
                }
            }
        }

        synthesizer
    }
}

#[cfg(feature = "compile")]
pub(crate) use build::from_dumps;

/// `EnglishSynthesizer.isException`: synthesized forms starting with an
/// apostrophe ("'d", "'ve", "'s"...) plus a fixed word list are dropped from
/// English synthesis results.
fn is_english_exception(w: &str) -> bool {
    w.starts_with('\'')
        || matches!(
            w,
            "ne'er" | "e'er" | "o'er" | "ol'" | "ma'am" | "n't" | "informations"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_serialize_like_a_vector_of_vectors() {
        let nested: Vec<Vec<u32>> = vec![vec![1, 2], vec![], vec![3, 4, 5]];
        let written = bincode::serialize(&nested).unwrap();
        let rows: Rows = bincode::deserialize(&written).unwrap();
        for (i, row) in nested.iter().enumerate() {
            assert_eq!(rows.get(i), &row[..]);
        }
        assert_eq!(bincode::serialize(&rows).unwrap(), written);
    }

    #[test]
    fn manual_and_removed() {
        let mut synth = Synthesizer::new(SynthesizerKind::Default);
        synth.insert_manual("run".into(), "VBZ".into(), "runs".into());
        synth.insert_removed("walk".into(), "VBP".into(), "walk".into());

        assert_eq!(synth.lookup("run", "VBZ"), vec!["runs".to_string()]);
        assert!(synth.lookup("walk", "VBP").is_empty());
        assert_eq!(
            synth.get_target_pos_tag(&["NN", "VBZ"], "XX"),
            "VBZ".to_string()
        );
    }

    #[test]
    fn english_kind_filters_apostrophe_forms() {
        // regression (E2): LT HE_VERB_AGR returned ["has", "had"] but corylus-grammar
        // also synthesized "'d" (have|VBD 'd in english_synth.dict);
        // EnglishSynthesizer.isException removes apostrophe-initial forms
        let mut synth = Synthesizer::new(SynthesizerKind::English);
        synth.insert_manual("have".into(), "VBD".into(), "'d".into());
        synth.insert_manual("have".into(), "VBD".into(), "had".into());
        synth.insert_manual("have".into(), "VBD".into(), "ne'er".into());
        synth.insert_manual("information".into(), "NNS".into(), "informations".into());

        assert_eq!(synth.lookup("have", "VBD"), vec!["had".to_string()]);
        assert!(synth.lookup("information", "NNS").is_empty());

        // other languages keep contracted forms
        let mut def = Synthesizer::new(SynthesizerKind::Default);
        def.insert_manual("have".into(), "VBD".into(), "'d".into());
        assert_eq!(def.lookup("have", "VBD"), vec!["'d".to_string()]);
    }
}
