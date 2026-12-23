//! Port of the word search in `morfologik.speller.Speller`, the engine behind LT's
//! `MorfologikSpeller`, and of the case handling the latter adds.
//!
//! The dictionary is one map from each form, as it is written, to 0 for a word of the
//! plain-text lists or its frequency rank + 1 for one of the binary dictionary.

use fst::raw::Fst;

/// Longest word searched, and size of the distance matrix.
const MAX_WORD: usize = 120;
/// `UPPER_SEARCH_LIMIT`: how many variants of the word are searched, plus one.
const MAX_VARIANTS: usize = 14;
const FREQ_RANGES: usize = 26;

/// Lowercase letters that decompose (NFD) into another one and a mark.
const DECOMPOSED: &[(char, &str)] = &[
    ('a', "àáâãäåāăąǎǟǡǻȁȃȧḁạảấầẩẫậắằẳẵặ"),
    ('b', "ḃḅḇ"),
    ('c', "çćĉċčḉ"),
    ('d', "ďḋḍḏḑḓ"),
    ('e', "èéêëēĕėęěȅȇȩḕḗḙḛḝẹẻẽếềểễệ"),
    ('f', "ḟ"),
    ('g', "ĝğġģǧǵḡ"),
    ('h', "ĥȟḣḥḧḩḫẖ"),
    ('i', "ìíîïĩīĭįǐȉȋḭḯỉị"),
    ('j', "ĵǰ"),
    ('k', "ķǩḱḳḵ"),
    ('l', "ĺļľḷḹḻḽ"),
    ('m', "ḿṁṃ"),
    ('n', "ñńņňǹṅṇṉṋ"),
    ('o', "òóôõöōŏőơǒǫǭȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợ"),
    ('p', "ṕṗ"),
    ('r', "ŕŗřȑȓṙṛṝṟ"),
    ('s', "śŝşšșṡṣṥṧṩ"),
    ('t', "ţťțṫṭṯṱẗ"),
    ('u', "ùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữự"),
    ('v', "ṽṿ"),
    ('w', "ŵẁẃẅẇẉẘ"),
    ('x', "ẋẍ"),
    ('y', "ýÿŷȳẏẙỳỵỷỹ"),
    ('z', "źżžẑẓẕ"),
    ('æ', "ǣǽ"),
    ('ø', "ǿ"),
    ('ſ', "ẛ"),
    ('ʒ', "ǯ"),
];

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The letter without marks, in lowercase.
fn base(c: char) -> char {
    let c = lower(c);
    if c.is_ascii() {
        return c;
    }
    DECOMPOSED
        .iter()
        .find(|(_, marked)| marked.contains(c))
        .map_or(c, |(plain, _)| *plain)
}

/// One side of a replacement pair: `^` and `$` tie it to the ends of the word.
struct Pattern {
    chars: Vec<char>,
    at_start: bool,
    at_end: bool,
}

impl Pattern {
    fn new(text: &str) -> Self {
        let at_start = text.starts_with('^');
        let at_end = text.ends_with('$');
        let plain = &text[usize::from(at_start)..text.len() - usize::from(at_end)];
        Pattern { chars: plain.chars().collect(), at_start, at_end }
    }

    fn is_at(&self, word: &[char], at: usize) -> bool {
        (!self.at_start || at == 0)
            && word.get(at..).map_or(false, |rest| rest.starts_with(&self.chars))
            && (!self.at_end || at + self.chars.len() == word.len())
    }
}

/// The replacement pairs, by the length of what they put in.
#[derive(Default)]
struct Pairs {
    to_one: Vec<(char, Pattern)>,
    to_two: Vec<([char; 2], Pattern)>,
    /// longer replacements are made in the word before the search
    rest: Vec<(Pattern, Vec<Vec<char>>)>,
}

impl Pairs {
    fn new(pairs: &[(String, String)]) -> Self {
        let mut out = Pairs::default();
        let mut keys: Vec<&String> = Vec::new();
        for (from, _) in pairs {
            if !keys.contains(&from) {
                keys.push(from);
            }
        }
        for key in keys {
            let mut rest = Vec::new();
            for (_, to) in pairs.iter().filter(|(from, _)| from == key) {
                let to: Vec<char> = to.chars().collect();
                match to[..] {
                    [c] => out.to_one.push((c, Pattern::new(key))),
                    [c, d] => out.to_two.push(([c, d], Pattern::new(key))),
                    _ => rest.push(to),
                }
            }
            if !rest.is_empty() {
                out.rest.push((Pattern::new(key), rest));
            }
        }
        out
    }

    /// `getAllReplacements`: the word and its variants with the long replacements.
    fn variants(&self, word: &[char], from: usize, level: usize) -> Vec<Vec<char>> {
        if level > 6 {
            return vec![word.to_vec()];
        }
        let first = self
            .rest
            .iter()
            .filter_map(|(key, to)| {
                let at = (from..word.len()).find(|&i| key.is_at(word, i))?;
                Some((at, key.chars.len(), to))
            })
            .min_by_key(|&(at, len, _)| (at, std::cmp::Reverse(len)));
        let (at, len, replacements) = match first {
            Some(first) => first,
            None => return vec![word.to_vec()],
        };
        let mut out = self.variants(word, at + len, level + 1);
        for to in replacements {
            // the word already has the replacement there
            let begin = (from + 1).saturating_sub(to.len());
            let there = (begin..word.len()).find(|&i| word[i..].starts_with(to));
            if to.len() > len && there.map_or(false, |i| i == at || i + to.len() == at + 1) {
                continue;
            }
            let changed = [&word[..at], &to[..], &word[at + len..]].concat();
            out.extend(self.variants(&changed, at + to.len(), level + 1));
        }
        out
    }
}

/// `HMatrix`: the diagonal band of the distance matrix.
struct Matrix {
    cells: Vec<usize>,
    distance: usize,
}

impl Matrix {
    const ROW: usize = MAX_WORD + 2;

    fn new(distance: usize) -> Self {
        let size = Self::ROW * (2 * distance + 3);
        let mut cells = vec![0; size];
        for i in 0..Self::ROW - distance - 1 {
            cells[i] = distance + 1;
            cells[size - i - 1] = distance + 1;
        }
        for i in 0..distance + 2 {
            cells[i * Self::ROW] = distance + 1 - i;
            cells[(i + distance + 1) * Self::ROW + i] = i;
        }
        Matrix { cells, distance }
    }

    fn at(&self, i: usize, j: usize) -> usize {
        (j + self.distance + 1).saturating_sub(i) * Self::ROW + j
    }

    fn get(&self, i: usize, j: usize) -> usize {
        self.cells.get(self.at(i, j)).copied().unwrap_or(self.distance + 1)
    }

    fn set(&mut self, i: usize, j: usize, value: usize) {
        let at = self.at(i, j);
        if let Some(cell) = self.cells.get_mut(at) {
            *cell = value;
        }
    }
}

/// How the dictionary compares letters.
pub(crate) struct Options<'a> {
    pub pairs: &'a [(String, String)],
    pub equivalent: &'a [(char, char)],
    pub ignore_diacritics: bool,
}

struct Search<'a> {
    fst: &'a Fst<&'a [u8]>,
    options: &'a Options<'a>,
    pairs: &'a Pairs,
    matrix: Matrix,
    word: Vec<char>,
    /// the letters of `word` without marks
    bases: Vec<char>,
    candidate: Vec<char>,
    candidate_bases: Vec<char>,
    max: usize,
    found: Vec<(usize, String)>,
}

/// The last replacement of a pattern by one letter: `matchAnyToTwo` does not undo it.
#[derive(Clone, Copy)]
struct Replaced<'p> {
    end: usize,
    text: &'p [char],
    by: char,
}

impl<'a> Search<'a> {
    fn equal(&self, word_index: usize) -> bool {
        let (x, y) = (self.word[word_index], self.candidate[self.candidate.len() - 1]);
        x == y
            || self.options.equivalent.contains(&(x, y))
            || (self.options.ignore_diacritics
                && self.bases[word_index] == self.candidate_bases[self.candidate.len() - 1])
    }

    fn ed(&mut self, i: usize, j: usize, word_index: usize) -> usize {
        let last = self.candidate.len() - 1;
        let result = if self.equal(word_index) {
            self.matrix.get(i, j)
        } else {
            let swapped = word_index > 0
                && last > 0
                && i > 0
                && j > 0
                && self.word[word_index] == self.candidate[last - 1]
                && self.word[word_index - 1] == self.candidate[last];
            let before = if swapped {
                self.matrix.get(i - 1, j - 1)
            } else {
                self.matrix.get(i, j)
            };
            1 + before.min(self.matrix.get(i + 1, j)).min(self.matrix.get(i, j + 1))
        };
        self.matrix.set(i + 1, j + 1, result);
        result
    }

    /// `cuted`: the least distance the candidate can still have.
    fn cut(&mut self, depth: usize, word_index: usize) -> usize {
        let from = depth.saturating_sub(self.max);
        let mut least = self.max + 1;
        for i in from..=depth + self.max {
            let at = word_index + i - depth;
            if at >= self.word.len() {
                break;
            }
            least = least.min(self.ed(i, depth, at));
        }
        least
    }

    /// Adds the candidate, whose pattern ends before `end` in the word.
    fn add(&mut self, distance: usize, end: usize) {
        let distance = distance + self.word.len().abs_diff(end);
        if distance <= self.max {
            self.found.push((distance, self.candidate.iter().collect()));
        }
    }

    fn any_to_two(&self, word_index: usize, replaced: Option<Replaced>) -> Option<usize> {
        let last = self.candidate.len() - 1;
        if last == 0 || word_index == 0 {
            return None;
        }
        let pair = &self.candidate[last - 1..];
        let at = word_index - 1;
        for (_, pattern) in self.pairs.to_two.iter().filter(|(to, _)| to == pair) {
            if pattern.at_start && at > 0 {
                continue;
            }
            if pattern.chars.len() == 2 && self.word.get(at..at + 2) == Some(pair) {
                return None;
            }
            let undoes = replaced.map_or(false, |r| {
                at < r.end && pattern.chars == [r.by] && pair == r.text
            });
            if pattern.is_at(&self.word, at) && !undoes {
                return Some(pattern.chars.len());
            }
        }
        None
    }

    /// `findRepl`. `bytes` holds the first bytes of a letter that is not complete yet.
    fn walk(
        &mut self,
        depth: usize,
        node: usize,
        bytes: &[u8],
        word_index: usize,
        replaced: Option<Replaced>,
    ) {
        for arc in self.fst.node(node).transitions() {
            let mut letter = bytes.to_vec();
            letter.push(arc.inp);
            let c = match std::str::from_utf8(&letter) {
                Ok(text) => text.chars().next().unwrap_or_default(),
                Err(_) => {
                    self.walk(depth, arc.addr, &letter, word_index, replaced);
                    continue;
                }
            };
            if self.candidate.len() + 1 >= MAX_WORD {
                continue;
            }
            self.candidate.push(c);
            self.candidate_bases.push(base(c));
            let next = self.fst.node(arc.addr);
            let is_end =
                next.is_final() && (self.word.len().abs_diff(word_index + 1)) <= self.max;
            let goes_on = !next.is_empty();

            if let Some(len) = self.any_to_two(word_index, replaced) {
                let before = match depth {
                    0 => self.matrix.distance + 1,
                    d => self.matrix.get(d - 1, d - 1),
                };
                if is_end {
                    self.add(before, word_index + len - 1);
                }
                if goes_on {
                    let kept = self.matrix.get(depth, depth);
                    self.matrix.set(depth, depth, before);
                    self.walk(depth, arc.addr, &[], word_index + len - 1, replaced);
                    self.matrix.set(depth, depth, kept);
                }
            }
            let pairs = self.pairs;
            let to_one = pairs
                .to_one
                .iter()
                .find(|(to, pattern)| *to == c && pattern.is_at(&self.word, word_index));
            if let Some((_, pattern)) = to_one {
                let end = word_index + pattern.chars.len();
                if is_end {
                    self.add(self.matrix.get(depth, depth), end);
                }
                if goes_on {
                    let replaced = Replaced { end, text: &pattern.chars, by: c };
                    self.walk(depth, arc.addr, &[], end, Some(replaced));
                }
            }
            if self.cut(depth, word_index) <= self.max {
                let i = (self.word.len() + depth).checked_sub(1 + word_index);
                if let (true, Some(i)) = (is_end, i) {
                    let distance = self.ed(i, depth, self.word.len() - 1);
                    if distance <= self.max {
                        self.found.push((distance, self.candidate.iter().collect()));
                    }
                }
                if goes_on {
                    self.walk(depth + 1, arc.addr, &[], word_index + 1, replaced);
                }
            }
            self.candidate.pop();
            self.candidate_bases.pop();
        }
    }
}

fn is_all_upper(word: &str) -> bool {
    word.chars().all(|c| !c.is_alphabetic() || !c.is_lowercase())
}

/// First letter in uppercase and no other.
fn is_capitalized(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !c.is_alphabetic() || c.is_lowercase())
}

pub(crate) fn is_mixed_case(word: &str) -> bool {
    !is_all_upper(word)
        && !is_capitalized(word)
        && word.chars().any(|c| c.is_alphabetic() && !c.is_lowercase())
}

/// `MorfologikMultiSpeller.getSuggestions`: words within `distance` of `word` and splits
/// of it in two words, the best first, in the case of `word`.
pub(crate) fn suggestions(
    fst: &Fst<&[u8]>,
    options: &Options,
    word: &str,
    distance: usize,
) -> Vec<String> {
    let mut found = similar_words(fst, options, word, distance);
    // LT searches the binary dictionary and the lists apart, and splits come in between
    let rank = |form: &str| fst.get(form.as_bytes()).map(|out| out.value() as usize);
    for (at, _) in word.char_indices().skip(1) {
        let (head, tail) = word.split_at(at);
        let known = |part: &str, lowered: bool| {
            rank(part).or_else(|| if lowered { rank(&part.to_lowercase()) } else { None })
        };
        let head_rank = known(head, head.starts_with(char::is_uppercase));
        if let (Some(a), Some(b)) = (head_rank, known(tail, is_capitalized(tail))) {
            if (a == 0) == (b == 0) {
                found.push((2 * FREQ_RANGES - 1, 1 + usize::from(a == 0), format!("{} {}", head, tail)));
            }
        }
    }
    found.sort_by_key(|&(weight, source, _)| (weight, source));

    let cased: fn(&str) -> String = if is_all_upper(word) {
        |form| form.to_uppercase()
    } else if word.starts_with(char::is_uppercase) {
        crate::builtins::uppercase_first_char
    } else {
        |form| form.to_string()
    };
    let mut seen = std::collections::HashSet::new();
    found
        .into_iter()
        .map(|(_, _, form)| {
            let changed = cased(&form);
            if changed == word || is_mixed_case(&form) { form } else { changed }
        })
        .filter(|form| form != word && seen.insert(form.clone()))
        .collect()
}

/// `Speller.findReplacementCandidates`: (weight, 0 or 2 for a word of the lists, form),
/// the best first.
pub(crate) fn similar_words(
    fst: &Fst<&[u8]>,
    options: &Options,
    word: &str,
    distance: usize,
) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = word.chars().collect();
    // LT gives up on long words, which are slow
    if chars.is_empty() || chars.len() >= 50 {
        return Vec::new();
    }
    let pairs = Pairs::new(options.pairs);
    let variants = pairs.variants(&chars, 0, 0);
    let mut found: Vec<(usize, String)> = Vec::new();
    if chars.len() > 1 {
        for variant in &variants {
            let form: String = variant.iter().collect();
            if fst.contains_key(form.as_bytes()) {
                found.push((0, form));
                continue;
            }
            let lower = form.to_lowercase();
            let mut rest = lower.chars();
            let capitalized =
                rest.next().map_or(String::new(), |c| c.to_uppercase().chain(rest).collect());
            let upper = form.to_uppercase();
            let known = |form: &String| fst.contains_key(form.as_bytes());
            found.extend(
                vec![lower, upper, capitalized].into_iter().filter(known).map(|form| (0, form)),
            );
        }
    }
    for (n, variant) in variants.into_iter().take(MAX_VARIANTS).enumerate() {
        if variant.len() < 4 && n > 0 {
            break;
        }
        let max = if variant.len() <= distance { variant.len() - 1 } else { distance };
        let mut search = Search {
            fst,
            options,
            pairs: &pairs,
            matrix: Matrix::new(distance),
            bases: variant.iter().map(|&c| base(c)).collect(),
            word: variant,
            candidate: Vec::new(),
            candidate_bases: Vec::new(),
            max,
            found: Vec::new(),
        };
        search.walk(0, fst.root().addr(), &[], 0, None);
        found.extend(search.found);
    }
    let mut out: Vec<(usize, usize, String)> = found
        .into_iter()
        .map(|(distance, form)| {
            let stored = fst.get(form.as_bytes()).map_or(0, |out| out.value() as usize);
            let weight = distance * FREQ_RANGES + FREQ_RANGES - 1 - stored.saturating_sub(1);
            (weight, if stored == 0 { 2 } else { 0 }, form)
        })
        .collect();
    out.sort_by_key(|&(weight, source, _)| (weight, source));
    let mut seen = std::collections::HashSet::new();
    out.retain(|(_, _, form)| form != word && seen.insert(form.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(words: &[(&str, u64)], pairs: &[(&str, &str)], word: &str, distance: usize) -> Vec<String> {
        let mut words = words.to_vec();
        words.sort();
        let map = fst::Map::from_iter(words).unwrap();
        let bytes = map.as_fst().as_bytes();
        let pairs: Vec<_> = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let options = Options { pairs: &pairs, equivalent: &[('b', 'v')], ignore_diacritics: true };
        suggestions(&Fst::new(bytes).unwrap(), &options, word, distance)
    }

    #[test]
    fn words_come_by_distance_then_frequency() {
        let words = [("casa", 20), ("cosa", 22), ("caso", 3), ("masas", 26), ("vaca", 5)];
        assert_eq!(found(&words, &[], "cassa", 1), ["casa"]);
        assert_eq!(found(&words, &[], "caza", 1), ["casa"]);
        assert_eq!(found(&words, &[], "Casx", 1), ["Casa", "Caso"]);
        assert_eq!(found(&words, &[], "baca", 1), ["vaca"]);
        assert_eq!(found(&[("cosa", 9), ("casa", 0)], &[], "cusa", 1), ["cosa", "casa"]);
    }

    #[test]
    fn pairs_go_one_way_and_long_ones_change_the_word_first() {
        let words = [("quiso", 9), ("tough", 9), ("philtre", 9)];
        assert_eq!(found(&words, &[("ki", "qui")], "kiso", 1), ["quiso"]);
        assert!(found(&words, &[("qui", "ki")], "kiso", 1).is_empty());
        assert_eq!(found(&words, &[("uff", "ough")], "tuff", 1), ["tough"]);
        assert_eq!(found(&words, &[("f", "ph")], "filtre", 1), ["philtre"]);
    }

    #[test]
    fn a_word_is_split_when_both_parts_come_from_the_same_dictionary() {
        let words = [("mini", 9), ("mote", 9), ("Zulu", 0)];
        assert_eq!(found(&words, &[], "minimote", 1), ["mini mote"]);
        assert!(found(&words, &[], "Zulumote", 1).is_empty());
    }
}
