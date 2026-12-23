//! Serializable data used by the Java-class runtime filters
//! ([crate::rule::filter_java]): speller dictionaries, multitoken
//! suggestion tables, confusion pairs and compound part lists.
//!
//! All of this is built at compile time from LanguageTool's resources and
//! stored once per language (on [crate::rules::Rules]), mirroring how LT
//! keeps these as static instances in the filter classes.

use serde::{Deserialize, Serialize};
use crate::utils::{bytes::Bytes, strings::StringList};
use std::collections::BTreeMap;

/// A speller vocabulary: an FST over lowercased word forms mapping to the
/// index of one original-cased form. Approximates LT's `MorfologikSpeller`, except for
/// es and en, which only fill `cased` and use the port in [super::morfologik].
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct SpellerDict {
    /// `fst::Map` data: lowercased form -> `(index << 5) | frequency`,
    /// where frequency is morfologik's 0..=25 rank (higher = more frequent).
    /// For case-sensitive dictionaries (pl: `fsa.dict.encoder=none`, no
    /// conversion) the keys keep their original case instead.
    pub map_bytes: Bytes,
    /// Original-cased forms (all case variants kept: "pero", "Pero").
    pub forms: StringList,
    /// per form, parallel to `forms`: morfologik frequency rank + 1 (1..=26),
    /// or 0 for a word that is not in the dictionary.
    pub freqs: Bytes,
    /// es, en: `fst::Map` data, each form as it is written -> its `freqs` value.
    #[serde(default)]
    pub cased: Bytes,
    /// Speller options from the morfologik .info, loaded at runtime from
    /// the <lang>_speller_meta.txt sidecar (no bin reformat):
    /// equivalent-chars substitute at cost 0, replacement-pairs are a
    /// single-edit block substitution.
    #[serde(skip)]
    pub eq_pairs: Vec<(char, char)>,
    #[serde(skip)]
    pub rp_pairs: Vec<(String, String)>,
    /// fsa.dict.speller.ignore-diacritics: candidate comparison runs on
    /// diacritics-stripped forms ('peroo' finds 'Perón', 'peroró').
    #[serde(skip)]
    pub ignore_diacritics: bool,
}

impl SpellerDict {
    pub fn is_empty(&self) -> bool {
        self.forms.is_empty() && self.cased.is_empty()
    }

    fn cased_fst(&self) -> fst::raw::Fst<&[u8]> {
        fst::raw::Fst::new(&self.cased[..]).expect("speller FST must be valid")
    }

    fn options(&self) -> super::morfologik::Options {
        super::morfologik::Options {
            pairs: &self.rp_pairs,
            equivalent: &self.eq_pairs,
            ignore_diacritics: self.ignore_diacritics,
        }
    }

    /// es, en: LT's `MorfologikMultiSpeller.getSuggestions`.
    pub fn suggestions(&self, word: &str, max_distance: usize) -> Vec<String> {
        super::morfologik::suggestions(&self.cased_fst(), &self.options(), word, max_distance)
    }

    /// es, en: the frequency rank (0..=25) of the word, or of its lowercase form.
    pub fn frequency(&self, word: &str) -> usize {
        let fst = self.cased_fst();
        let rank = |w: &str| fst.get(w).map_or(0, |out| (out.value() as usize).saturating_sub(1));
        match rank(word) {
            0 => rank(&word.to_lowercase()),
            found => found,
        }
    }

    fn map(&self) -> fst::Map<&[u8]> {
        fst::Map::new(&self.map_bytes[..]).expect("speller FST must be valid")
    }

    /// Whether `word` is in the speller vocabulary (case-insensitively).
    pub fn is_known(&self, word: &str) -> bool {
        if word.is_empty() {
            return false;
        }
        if !self.cased.is_empty() {
            return self.is_correct(word);
        }
        let lower = word.to_lowercase();
        self.map().get(&lower).is_some()
    }

    /// morfologik `isMisspelled` negated: the exact form, the lowercase form of a
    /// word that is not mixed case, or the capitalized form of an all-caps word.
    pub fn is_correct(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        let has = |w: &str| {
            if !self.cased.is_empty() {
                return self.cased_fst().contains_key(w);
            }
            let (first, count) = self.map().get(w.to_lowercase()).map_or((0, 0), Self::unpack);
            (first..first + count).any(|k| self.forms.get(k) == Some(w))
        };
        if has(word) {
            return true;
        }
        let mut chars = word.chars();
        let head = chars.next().map_or(false, char::is_uppercase);
        let tail_upper = chars.clone().any(char::is_uppercase);
        let all_upper = word.chars().all(|c| !c.is_lowercase());
        if tail_upper && !all_upper {
            return false;
        }
        let capitalized: String = lower
            .chars()
            .enumerate()
            .flat_map(|(i, c)| if i == 0 { c.to_uppercase().collect() } else { vec![c] })
            .collect();
        has(&lower) || (head && all_upper && has(&capitalized))
    }

    fn unpack(value: u64) -> (usize, usize) {
        (((value >> 10) as usize), ((value >> 5) & 0x1F) as usize)
    }

    /// Finds words within `max_distance` Damerau-Levenshtein (OSA) edits of
    /// `word`, ordered by (distance, form). Mirrors `MorfologikSpeller.findSimilarWords`.
    ///
    /// Candidates come from the FST's Levenshtein automaton (a superset of the
    /// Damerau neighborhood; each candidate is verified with the true
    /// restricted-Damerau distance). Ordered like morfologik's `Speller`:
    /// by edit distance, then by descending dictionary frequency; ties keep
    /// the (alphabetical) automaton order.
    pub fn find_similar(&self, word: &str, max_distance: usize) -> Vec<String> {
        if !self.cased.is_empty() {
            return self.find_similar_cased(word, max_distance);
        }
        self.forms_only(self.find_similar_scored(word, max_distance, false))
    }

    /// Like [SpellerDict::find_similar] with morfologik's `ignore-diacritics`
    /// option: comparisons run on diacritics-stripped forms.
    pub fn find_similar_ignoring_diacritics(
        &self,
        word: &str,
        max_distance: usize,
    ) -> Vec<String> {
        if !self.cased.is_empty() {
            return self.find_similar_cased(word, max_distance);
        }
        self.forms_only(self.find_similar_scored(word, max_distance, true))
    }

    fn find_similar_cased(&self, word: &str, max_distance: usize) -> Vec<String> {
        let (fst, options) = (self.cased_fst(), self.options());
        super::morfologik::similar_words(&fst, &options, word, max_distance)
            .into_iter()
            .map(|(_, _, form)| form)
            .collect()
    }

    fn forms_only(&self, scored: Vec<(usize, u8, String)>) -> Vec<String> {
        scored.into_iter().map(|(_, _, form)| form).collect()
    }

    /// Candidates as `(distance, frequency, form)`, best first.
    pub fn find_similar_scored(
        &self,
        word: &str,
        max_distance: usize,
        ignore_diacritics: bool,
    ) -> Vec<(usize, u8, String)> {
        let fold = |text: &str| -> Vec<char> {
            let text = text.to_string();
            if ignore_diacritics {
                remove_diacritics(&text).chars().collect()
            } else {
                text.chars().collect()
            }
        };
        let lower = if ignore_diacritics {
            remove_diacritics(&word.to_lowercase())
        } else {
            word.to_lowercase()
        };
        let mut out: Vec<(usize, u8, String)> = Vec::new();
        let lower_len = lower.chars().count();
        let map = self.map();
        let mut search = Search::new(
            fold(&lower),
            &self.eq_pairs,
            &self.rp_pairs,
            max_distance,
        );

        search.walk(map.as_fst(), &fold, &mut |key, d, value| {
            // d == 0 with folding means the form differs only in diacritics
            // from the word ('miercoles' vs 'miércoles') — LT still suggests
            // it (the word itself is excluded by the exact-string check below)
            // for a miscased word ('english') the other casing is the suggestion
            if (d == 0 && key == lower && self.is_correct(word))
                || key.chars().count().abs_diff(lower_len) > max_distance
            {
                return;
            }
            let (first, count) = Self::unpack(value);
            for k in first..first + count {
                if let Some(form) = self.forms.get(k) {
                    // exclude only the exact original word
                    if form == word {
                        continue;
                    }
                    let freq = self.freqs.get(k).copied().unwrap_or(0);
                    out.push((d, freq, form.to_string()));
                }
            }
        });

        // stable sort: distance asc, frequency desc, then the original-cased
        // form byte order (LT's stable sort keeps the dictionary iteration
        // order for (d, freq) ties — probed 'hatsap': Hafsa < Hassan < Hasán
        // < WHATSAPP < WhatsApp < hatea)
        out.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.as_bytes().cmp(b.2.as_bytes()))
        });
        out.dedup_by(|a, b| a.2 == b.2);
        out
    }
}

/// Depth-first walk of the dictionary FST with one distance row per key character,
/// dropping a branch once no longer key can come within `max`. The distance is the
/// one of [osa_distance_ext]: rows are key characters, columns query characters.
struct Search<'a> {
    query: Vec<char>,
    eq_pairs: &'a [(char, char)],
    /// Replacement pairs in both directions, as (query side, key side); only the
    /// ones whose query side occurs in the query.
    pairs: Vec<(Vec<char>, Vec<char>)>,
    max: usize,
    key: Vec<char>,
    rows: Vec<Vec<usize>>,
    bytes: Vec<u8>,
}

impl<'a> Search<'a> {
    fn new(
        query: Vec<char>,
        eq_pairs: &'a [(char, char)],
        rp_pairs: &[(String, String)],
        max: usize,
    ) -> Self {
        let chars = |s: &String| s.chars().collect::<Vec<_>>();
        let pairs: Vec<_> = rp_pairs
            .iter()
            .flat_map(|(p, q)| vec![(chars(p), chars(q)), (chars(q), chars(p))])
            .filter(|(from, _)| from.is_empty() || query.windows(from.len()).any(|w| w == &from[..]))
            .collect();
        let first_row = (0..=query.len()).collect();

        Search {
            query,
            eq_pairs,
            pairs,
            max,
            key: Vec::new(),
            rows: vec![first_row],
            bytes: Vec::new(),
        }
    }

    fn push(&mut self, c: char) {
        self.key.push(c);
        let j = self.key.len();
        let mut row = vec![j; self.query.len() + 1];

        for i in 1..=self.query.len() {
            let q = self.query[i - 1];
            let same = q == c
                || self
                    .eq_pairs
                    .iter()
                    .any(|&(x, y)| (x == q && y == c) || (x == c && y == q));
            let prev = &self.rows[j - 1];
            let mut d = (row[i - 1] + 1)
                .min(prev[i] + 1)
                .min(prev[i - 1] + if same { 0 } else { 1 });
            if i > 1 && j > 1 && q == self.key[j - 2] && self.query[i - 2] == c {
                d = d.min(self.rows[j - 2][i - 2] + 1);
            }
            for (from, to) in &self.pairs {
                if i >= from.len()
                    && j >= to.len()
                    && self.query[i - from.len()..i] == from[..]
                    && self.key[j - to.len()..j] == to[..]
                {
                    let row_before = if to.is_empty() {
                        &row
                    } else {
                        &self.rows[j - to.len()]
                    };
                    d = d.min(row_before[i - from.len()] + 1);
                }
            }
            row[i] = d;
        }
        self.rows.push(row);
    }

    /// Whether a longer key can still come within `max`: through the last two rows,
    /// or through a replacement pair whose key side is only partly read.
    fn reachable(&self) -> bool {
        let j = self.key.len();
        let below = |row: &[usize], max: usize| row.iter().any(|&d| d <= max);

        self.rows.iter().rev().take(2).any(|row| below(row, self.max))
            || self.pairs.iter().any(|(_, to)| {
                (1..to.len().min(j + 1))
                    .any(|read| self.key[j - read..] == to[..read] && below(&self.rows[j - read], self.max - 1))
            })
    }

    fn walk(
        &mut self,
        fst: &fst::raw::Fst<&[u8]>,
        fold: &dyn Fn(&str) -> Vec<char>,
        found: &mut dyn FnMut(&str, usize, u64),
    ) {
        self.visit(fst, fst.root().addr(), 0, fold, found);
    }

    fn visit(
        &mut self,
        fst: &fst::raw::Fst<&[u8]>,
        addr: usize,
        output: u64,
        fold: &dyn Fn(&str) -> Vec<char>,
        found: &mut dyn FnMut(&str, usize, u64),
    ) {
        let node = fst.node(addr);
        if node.is_final() {
            let d = self.rows[self.rows.len() - 1][self.query.len()];
            if d <= self.max {
                let key = String::from_utf8_lossy(&self.bytes).into_owned();
                found(&key, d, output + node.final_output().value());
            }
        }
        for t in node.transitions() {
            self.bytes.push(t.inp);
            // rows advance per character, the FST per byte
            let start = self
                .bytes
                .iter()
                .rposition(|b| b & 0xC0 != 0x80)
                .unwrap_or(0);
            let chars = std::str::from_utf8(&self.bytes[start..]).ok().map(|c| fold(c));
            let pushed = chars.as_ref().map_or(0, |chars| chars.len());
            for c in chars.iter().flatten() {
                self.push(*c);
            }
            if pushed == 0 || self.reachable() {
                self.visit(fst, t.addr, output + t.out.value(), fold, found);
            }
            self.key.truncate(self.key.len() - pushed);
            self.rows.truncate(self.rows.len() - pushed);
            self.bytes.pop();
        }
    }
}

/// OSA distance with morfologik speller options: equivalent chars (from
/// .info `equivalent-chars`, e.g. es b↔v) substitute at cost 0, and
/// replacement pairs (.info `replacement-pairs`, e.g. es ke↔que) are a
/// single-edit block substitution in either direction.
pub fn osa_distance_ext(
    a: &str,
    b: &str,
    eq_pairs: &[(char, char)],
    precomputed_pairs: &[(Vec<char>, Vec<char>)],
) -> usize {
    if eq_pairs.is_empty() && precomputed_pairs.is_empty() {
        return osa_distance(a, b);
    }
    let pairs = precomputed_pairs;
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    let equiv = |x: char, y: char| -> bool {
        if x == y {
            return true;
        }
        eq_pairs.iter().any(|&(p, q)| (p == x && q == y) || (p == y && q == x))
    };
    for i in 1..=n {
        for j in 1..=m {
            let cost = if equiv(a[i - 1], b[j - 1]) { 0 } else { 1 };
            let mut d = (dp[i][j - 1] + 1)
                .min(dp[i - 1][j] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(dp[i - 2][j - 2] + 1);
            }
            // replacement pairs as a block substitution (cost 1)
            for (pc, qc) in pairs.iter() {
                let (pi, qj) = (pc.len(), qc.len());
                if i >= pi && j >= qj && a[i - pi..i] == pc[..] && b[j - qj..j] == qc[..] {
                    d = d.min(dp[i - pi][j - qj] + 1);
                }
                // both directions
                if i >= qj && j >= pi && a[i - qj..i] == qc[..] && b[j - pi..j] == pc[..] {
                    d = d.min(dp[i - qj][j - pi] + 1);
                }
            }
            dp[i][j] = d;
        }
    }
    dp[n][m]
}

/// Restricted Damerau-Levenshtein (optimal string alignment) distance.
pub fn osa_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());

    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }

    let mut prev_prev = vec![0usize; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];

    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut d = (curr[j - 1] + 1).min(prev[j] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev_prev[j - 2] + 1);
            }
            curr[j] = d;
        }
        prev_prev.copy_from_slice(&prev);
        prev.copy_from_slice(&curr);
    }

    prev[m]
}

/// Plain Levenshtein distance (as used by `MultitokenSpeller`).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());

    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }

    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];

    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            curr[j] = (curr[j - 1] + 1).min(prev[j] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[m]
}

/// Mirrors LT's `MultitokenSpeller`: a naive multiword speller that provides
/// suggestions for multitoken expressions from word lists.
#[derive(Serialize, Deserialize, Default)]
pub struct MultitokenSuggester {
    /// first char of the normalized key -> (normalized key -> original lines)
    pub by_char: BTreeMap<char, BTreeMap<String, Vec<String>>>,
    /// normalized key without spaces -> original lines
    pub no_spaces: BTreeMap<String, Vec<String>>,
}

impl MultitokenSuggester {
    pub fn is_empty(&self) -> bool {
        self.no_spaces.is_empty() && self.by_char.is_empty()
    }

    /// Normalization used for keys: lowercase, remove diacritics, `-` -> space.
    pub fn normalize_key(word: &str) -> String {
        remove_diacritics(&word.to_lowercase()).replace('-', " ")
    }
}

/// Removes common Latin diacritics (mirrors `StringTools.removeDiacritics`
/// closely enough for key normalization).
pub fn remove_diacritics(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'ā' => "a".chars().collect::<Vec<_>>(),
            'é' | 'è' | 'ê' | 'ë' | 'ē' => "e".chars().collect(),
            'í' | 'ì' | 'î' | 'ï' | 'ī' => "i".chars().collect(),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ō' => "o".chars().collect(),
            'ú' | 'ù' | 'û' | 'ü' | 'ū' => "u".chars().collect(),
            'ý' | 'ÿ' => "y".chars().collect(),
            'ñ' => "n".chars().collect(),
            'ç' => "c".chars().collect(),
            'š' => "s".chars().collect(),
            'ž' => "z".chars().collect(),
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => "a".chars().collect(),
            'É' | 'È' | 'Ê' | 'Ë' => "e".chars().collect(),
            'Í' | 'Ì' | 'Î' | 'Ï' => "i".chars().collect(),
            'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => "o".chars().collect(),
            'Ú' | 'Ù' | 'Û' | 'Ü' => "u".chars().collect(),
            'Ý' => "y".chars().collect(),
            'Ñ' => "n".chars().collect(),
            'Ç' => "c".chars().collect(),
            'Š' => "s".chars().collect(),
            'Ž' => "z".chars().collect(),
            _ => c.to_string().chars().collect(),
        })
        .collect()
}

/// Whether the string contains any character with a diacritic.
pub fn has_diacritics(s: &str) -> bool {
    let lower = s.to_lowercase();
    lower != remove_diacritics(&lower)
}

/// All auxiliary data the Java filters need, built per language at compile time.
#[derive(Serialize, Deserialize, Default)]
pub struct FilterData {
    pub speller: Option<SpellerDict>,
    pub multitoken: Option<MultitokenSuggester>,
    /// `wrong-form` (lowercased) -> `[(correct form, postag)]`
    pub confusion_pairs: Option<BTreeMap<String, Vec<(String, String)>>>,
    /// Whether the MultitokenSpellerFilter should additionally check the
    /// plain speller (LT does this for en).
    #[serde(default)]
    pub multitoken_speller_check: bool,
    /// LT `AbstractSimpleReplaceRule` tables that are not XML rules: the English
    /// contractions. Phrase-level `wrong=correct` pairs, matched case-sensitively.
    #[serde(default)]
    pub simple_replace: Option<Vec<SimpleReplaceTable>>,
}

/// Wrong phrases indexed by their first word, with the id prefix the
/// language's SimpleReplaceRule uses (`NL_SIMPLE_REPLACE` for nl).
fn default_true() -> bool { true }

#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct SimpleReplaceTable {
    pub prefix: String,
    /// Whether sub-rule ids get the wrong-phrase suffix (nl's
    /// AbstractSimpleReplaceRule2 does, en's older one does not)
    #[serde(default = "default_true")]
    pub sub_ids: bool,
    /// first word of the wrong phrase -> [(wrong phrase, correct phrases)]
    pub by_first_word: BTreeMap<String, Vec<(String, Vec<String>)>>,
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn walk_finds_what_comparing_every_key_finds() {
        let mut keys = vec![
            "casa", "caza", "cama", "queso", "keso", "phone", "fone", "miércoles", "vaca", "baca",
            "a", "ab", "ba", "accion", "acxion", "xx",
        ];
        keys.sort_unstable();
        let mut builder = fst::MapBuilder::memory();
        for (i, key) in keys.iter().enumerate() {
            builder.insert(key, i as u64).unwrap();
        }
        let bytes = builder.into_inner().unwrap();
        let map = fst::Map::new(&bytes[..]).unwrap();
        let eq = [('b', 'v')];
        let rp = [("ke".to_string(), "que".to_string()), ("f".to_string(), "ph".to_string()), ("x".to_string(), "cc".to_string())];
        let chars: Vec<_> = rp
            .iter()
            .map(|(p, q)| (p.chars().collect::<Vec<_>>(), q.chars().collect::<Vec<_>>()))
            .collect();
        let fold = |s: &str| remove_diacritics(s).chars().collect::<Vec<_>>();

        for query in &["casa", "kesso", "fhone", "miercoles", "baka", "acion", "x", "ab"] {
            for max in 1..=3 {
                let expected: Vec<_> = keys
                    .iter()
                    .map(|k| (k.to_string(), osa_distance_ext(query, &remove_diacritics(k), &eq, &chars)))
                    .filter(|(_, d)| *d <= max)
                    .collect();
                let mut actual = Vec::new();
                Search::new(fold(query), &eq, &rp, max)
                    .walk(map.as_fst(), &fold, &mut |k, d, _| actual.push((k.to_string(), d)));
                assert_eq!(actual, expected, "{} {}", query, max);
            }
        }
    }
}
