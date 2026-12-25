//! An abstraction on top of Regular Expressions to add support for Serialization and
//! to modularize the Regex backend.
//! Adapts the approach from https://github.com/trishume/syntect/pull/270 with feature flags for the
//! different backends.

use super::load;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
    time::Instant,
};

pub use regex_impl::{CaptureMatches, Captures, Match, Matches};

/// Clones, and equal patterns of one load, share the pattern and its compiled form.
#[derive(Debug, Clone)]
pub struct Regex(Arc<Pattern>);

#[derive(Debug)]
struct Pattern {
    regex_str: String,
    regex: OnceCell<regex_impl::Regex>,
}

impl Serialize for Regex {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Regex {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let regex_str = String::deserialize(deserializer)?;
        Ok(Regex(load::shared(regex_str, |regex_str| {
            Regex::new(regex_str.clone()).0
        })))
    }
}

impl Hash for Regex {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Regex {
    /// Gets the pattern string.
    pub fn as_str(&self) -> &str {
        &self.0.regex_str
    }

    /// Create a new regex from the pattern string.
    ///
    /// Note that the regex compilation happens on first use, which is why this method does not
    /// return a result.
    pub fn new(regex_str: String) -> Self {
        Regex(Arc::new(Pattern {
            regex_str,
            regex: OnceCell::new(),
        }))
    }

    #[cfg(test)]
    pub(crate) fn shares_with(&self, other: &Regex) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Check whether the pattern compiles as a valid regex.
    #[allow(dead_code)] // used only in compile module
    pub fn try_compile(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
        regex_impl::Regex::new(self.as_str()).map(|_| ())
    }

    fn regex(&self) -> &regex_impl::Regex {
        self.0.regex.get_or_init(|| {
            regex_impl::Regex::new(self.as_str())
                .unwrap_or_else(|_| panic!("regex string should be pre-tested: {}", self.as_str()))
        })
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.regex().is_match(text)
    }

    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> regex_impl::CaptureMatches<'r, 't> {
        self.regex().captures_iter(text)
    }

    /// Like [Regex::captures_iter], but the matches end when `deadline` has passed.
    pub fn captures_iter_until<'r, 't>(
        &'r self,
        text: &'t str,
        deadline: Option<Instant>,
    ) -> regex_impl::CaptureMatches<'r, 't> {
        self.regex().captures_iter_until(text, deadline)
    }

    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> regex_impl::Matches<'r, 't> {
        self.regex().find_iter(text)
    }

    #[allow(dead_code)] // used only in compile module
    pub fn captures_len(&self) -> usize {
        self.regex().captures_len()
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<regex_impl::Captures<'t>> {
        self.regex().captures(text)
    }

    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        self.regex().replace_all(text, replacement)
    }
}

#[cfg(feature = "regex-fancy")]
mod regex_impl_fancy {
    pub use fancy_regex::{Captures, Match};
    use std::error::Error;
    pub struct Matches<'r, 't>(fancy_regex::Matches<'r, 't>);

    impl<'r, 't> Iterator for Matches<'r, 't> {
        type Item = Match<'t>;

        fn next(&mut self) -> Option<Self::Item> {
            match self.0.next() {
                Some(Ok(mat)) => Some(mat),
                // stop if an error is encountered
                None | Some(Err(_)) => None,
            }
        }
    }

    pub struct CaptureMatches<'r, 't>(fancy_regex::CaptureMatches<'r, 't>);

    impl<'r, 't> Iterator for CaptureMatches<'r, 't> {
        type Item = Captures<'t>;

        fn next(&mut self) -> Option<Self::Item> {
            match self.0.next() {
                Some(Ok(caps)) => Some(caps),
                // stop if an error is encountered
                None | Some(Err(_)) => None,
            }
        }
    }

    #[derive(Debug)]
    pub struct Regex {
        regex: fancy_regex::Regex,
    }

    impl Regex {
        pub fn new(regex_str: &str) -> Result<Self, Box<dyn Error + Send + Sync + 'static>> {
            Ok(Regex {
                regex: fancy_regex::Regex::new(regex_str)?,
            })
        }

        pub fn is_match(&self, text: &str) -> bool {
            // errors are treated as non-matches
            self.regex.is_match(text).unwrap_or(false)
        }

        pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CaptureMatches<'r, 't> {
            CaptureMatches(self.regex.captures_iter(text))
        }

        /// shortcut: no deadline inside a search, needed only if this backend is shipped
        pub fn captures_iter_until<'r, 't>(
            &'r self,
            text: &'t str,
            _: Option<std::time::Instant>,
        ) -> CaptureMatches<'r, 't> {
            self.captures_iter(text)
        }

        pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> Matches<'r, 't> {
            Matches(self.regex.find_iter(text))
        }

        pub fn captures_len(&self) -> usize {
            self.regex.captures_len()
        }

        pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
            match self.regex.captures(text) {
                Ok(Some(captures)) => Some(captures),
                // errors treated as not matching
                Ok(None) | Err(_) => None,
            }
        }

        pub fn replace_all<'t>(&self, text: &'t str, replacement: &str) -> String {
            let mut index = 0;
            let mut out: Vec<String> = Vec::new();

            for captures in self.captures_iter(text) {
                let mat = captures.get(0).expect("0th capture group exists");

                out.push(text[index..mat.start()].to_string());

                let mut replacement = replacement.to_string();
                for i in 1..captures.len() {
                    replacement = replacement.replace(
                        &format!("${}", i),
                        captures.get(i).map_or("", |x| x.as_str()),
                    );
                }

                out.push(replacement);
                index = mat.end();
            }

            if index != text.len() {
                out.push(text[index..].to_string());
            }

            out.join("")
        }
    }
}

#[cfg(feature = "regex-onig")]
#[allow(dead_code)]
mod regex_impl_onig {
    use std::error::Error;
    use std::time::Instant;

    /// Steps back in one search. The limit of Oniguruma, 100 times as high, let the
    /// segmentation of an open parenthesis run for seconds and then failed.
    const RETRY_LIMIT: u32 = 100_000;

    /// Steps back in one search, times the bytes it sees: each step back can come after a
    /// walk to the end. A search cannot ask the time, and with only the limit above one
    /// took 0.8 s on a Mac and 1.9 s on a slower PC.
    const SEARCH_WORK: usize = 40_000_000;

    /// How far a match can see. The steps forward have no limit of their own, so on a text
    /// of 30,000 characters one search could run for seconds. Only a pair of parentheses or
    /// quotes with more than this between them is read in another way.
    const REACH: usize = 4096;

    fn limits(in_search: u32) -> onig::MatchParam {
        let mut limits = onig::MatchParam::default();
        limits.set_retry_limit_in_match(RETRY_LIMIT);
        // Safety: `limits` owns the parameters it points to
        unsafe {
            onig_sys::onig_set_retry_limit_in_search_of_match_param(
                limits.as_raw(),
                in_search.into(),
            );
        }
        limits
    }

    /// Goes over the matches as `onig::FindCaptures` does.
    pub struct CaptureMatches<'r, 't> {
        regex: &'r Regex,
        text: &'t str,
        last_end: usize,
        last_match_end: Option<usize>,
        deadline: Option<Instant>,
    }

    #[derive(Debug)]
    pub struct Captures<'t>(onig::Region, &'t str);

    pub struct Matches<'r, 't>(CaptureMatches<'r, 't>);

    #[derive(Debug)]
    pub struct Match<'t> {
        text: &'t str,
        start: usize,
        end: usize,
    }

    impl<'t> Match<'t> {
        pub fn start(&self) -> usize {
            self.start
        }

        pub fn end(&self) -> usize {
            self.end
        }

        pub fn as_str(&self) -> &'t str {
            self.text
        }
    }

    impl<'t> Captures<'t> {
        pub fn get(&self, index: usize) -> Option<Match<'t>> {
            let (start, end) = self.0.pos(index)?;

            Some(Match { text: &self.1[start..end], start, end })
        }

        pub fn iter(&'t self) -> impl Iterator<Item = Option<Match<'t>>> {
            (0..self.len()).map(move |i| self.get(i))
        }

        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        pub fn len(&self) -> usize {
            self.0.len()
        }
    }

    impl<'r, 't> Iterator for CaptureMatches<'r, 't> {
        type Item = Captures<'t>;

        fn next(&mut self) -> Option<Self::Item> {
            while self.last_end <= self.text.len() {
                let captures = self.regex.captures_from(self.text, self.last_end, self.deadline)?;
                let (start, end) = captures.0.pos(0)?;
                // an empty match right after the last one would repeat forever
                if start == end && self.last_match_end == Some(end) {
                    let next = self.text[self.last_end..].chars().next();
                    self.last_end += next.map_or(1, char::len_utf8);
                    continue;
                }
                self.last_end = end;
                self.last_match_end = Some(end);
                return Some(captures);
            }
            None
        }
    }

    impl<'r, 't> Iterator for Matches<'r, 't> {
        type Item = Match<'t>;

        fn next(&mut self) -> Option<Self::Item> {
            self.0.next()?.get(0)
        }
    }

    #[derive(Debug)]
    pub struct Regex {
        regex: onig::Regex,
    }

    impl Regex {
        pub fn new(regex_str: &str) -> Result<Self, Box<dyn Error + Send + Sync + 'static>> {
            let mut case_sensitive = true;
            let regex_str = if let Some(stripped) = regex_str.strip_suffix("(?i)") {
                case_sensitive = false;
                stripped
            } else {
                regex_str
            };

            let regex = onig::Regex::with_options(
                regex_str,
                onig::RegexOptions::REGEX_OPTION_CAPTURE_GROUP
                    | if case_sensitive {
                        onig::RegexOptions::REGEX_OPTION_NONE
                    } else {
                        onig::RegexOptions::REGEX_OPTION_IGNORECASE
                    },
                onig::Syntax::default(),
            )?;

            Ok(Regex { regex })
        }

        /// The first match that starts at byte `from` or later, if it is found before the
        /// deadline. A match sees `REACH` bytes after its start at least, and not much more.
        /// Where a pattern takes too many steps from one start, that start is no match and
        /// the search goes on with the next one. (The calls of `onig` without match
        /// parameters panic instead.)
        fn captures_from<'t>(
            &self,
            text: &'t str,
            from: usize,
            deadline: Option<Instant>,
        ) -> Option<Captures<'t>> {
            const OPTIONS: onig::SearchOptions = onig::SearchOptions::SEARCH_OPTION_NONE;
            let is_over = || deadline.map_or(false, |deadline| Instant::now() >= deadline);
            // `at`, or the start of the next character
            let boundary = |at: usize| (at..text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());

            let mut region = onig::Region::new();
            let mut start = from;
            while !is_over() {
                let end = boundary(start + 2 * REACH);
                // the starts after this one do not see enough yet
                let last = if end == text.len() { end } else { boundary(start + REACH) };
                // The text itself is cut: a search with a range that ends before the text
                // also takes that for the end of what a match sees.
                let part = &text[..end];
                let steps = (SEARCH_WORK / part[start..].len().max(1)).min(RETRY_LIMIT as usize);
                let limits_here = limits(steps as u32);
                match self.regex.search_with_param(part, start, end, OPTIONS, Some(&mut region), limits_here) {
                    Ok(Some(at)) if at <= last => return Some(Captures(region, text)),
                    Ok(_) => {}
                    // the limit counts for all the starts together: try them one by one
                    Err(_) => {
                        let starts = (start..=last).filter(|at| text.is_char_boundary(*at));
                        for at in starts.take_while(|_| !is_over()) {
                            let part = &text[..boundary(at + REACH)];
                            let limits_here = limits(RETRY_LIMIT);
                            let found =
                                self.regex.match_with_param(part, at, OPTIONS, Some(&mut region), limits_here);
                            if let Ok(Some(_)) = found {
                                return Some(Captures(region, text));
                            }
                        }
                    }
                }
                if end == text.len() {
                    return None;
                }
                start = last;
            }
            None
        }

        pub fn is_match(&self, text: &str) -> bool {
            let length = self.regex.match_with_param(
                text,
                0,
                onig::SearchOptions::SEARCH_OPTION_WHOLE_STRING,
                None,
                limits(RETRY_LIMIT),
            );
            length.ok().flatten() == Some(text.len())
        }

        pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CaptureMatches<'r, 't> {
            self.captures_iter_until(text, None)
        }

        pub fn captures_iter_until<'r, 't>(
            &'r self,
            text: &'t str,
            deadline: Option<Instant>,
        ) -> CaptureMatches<'r, 't> {
            CaptureMatches { regex: self, text, last_end: 0, last_match_end: None, deadline }
        }

        pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> Matches<'r, 't> {
            Matches(self.captures_iter(text))
        }

        pub fn captures_len(&self) -> usize {
            self.regex.captures_len() + 1
        }

        pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
            self.captures_from(text, 0, None)
        }

        pub fn replace_all(&self, text: &str, replacement: &str) -> String {
            let mut out = String::with_capacity(text.len());
            let mut copied = 0;
            for captures in self.captures_iter(text) {
                let (start, end) = match captures.0.pos(0) {
                    Some(whole) => whole,
                    None => break,
                };
                let mut replacement = replacement.to_owned();
                for i in 1..captures.len() {
                    let group = captures.get(i).map_or("", |group| group.as_str());
                    replacement = replacement.replace(&format!("${}", i), group);
                }
                out.push_str(&text[copied..start]);
                out.push_str(&replacement);
                copied = end;
            }
            out.push_str(&text[copied..]);
            out
        }
    }
}

#[cfg(feature = "regex-all-test")]
mod regex_impl_all {
    //! This backend is only used for testing. It uses all other backends and assert they do the same thing.

    use super::{regex_impl_fancy as impl_fancy, regex_impl_onig as impl_onig};
    pub use impl_fancy::{CaptureMatches, Captures, Match, Matches};
    use itertools::{EitherOrBoth, Itertools};
    use std::error::Error;

    macro_rules! option_eq {
        ($a:expr, $b:expr) => {
            match (&$a, &$b) {
                (&Some(ref lhs), &Some(ref rhs)) if lhs == rhs => true,
                (&None, &None) => true,
                _ => false,
            }
        };
    }

    impl<'t> PartialEq<Match<'t>> for impl_onig::Match<'t> {
        fn eq(&self, other: &impl_fancy::Match<'t>) -> bool {
            self.start() == other.start()
                && self.end() == other.end()
                && self.as_str() == other.as_str()
        }
    }

    impl<'t> PartialEq<Captures<'t>> for impl_onig::Captures<'t> {
        fn eq(&self, other: &impl_fancy::Captures<'t>) -> bool {
            self.len() == other.len()
                && self.iter().zip(other.iter()).all(|(a, b)| option_eq!(a, b))
        }
    }

    #[derive(Debug)]
    pub struct Regex {
        fancy_regex: impl_fancy::Regex,
        onig_regex: impl_onig::Regex,
    }

    impl Regex {
        pub fn new(regex_str: &str) -> Result<Self, Box<dyn Error + Send + Sync + 'static>> {
            let fancy_regex = impl_fancy::Regex::new(regex_str);
            let onig_regex = impl_onig::Regex::new(regex_str);

            Ok(Regex {
                fancy_regex: fancy_regex?,
                onig_regex: onig_regex?,
            })
        }

        pub fn is_match(&self, text: &str) -> bool {
            let match_fancy = self.fancy_regex.is_match(text);

            assert_eq!(
                match_fancy,
                self.onig_regex.is_match(text),
                "{} {:?}",
                text,
                self.fancy_regex
            );
            match_fancy
        }

        pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CaptureMatches<'r, 't> {
            assert!(
                self.fancy_regex
                    .captures_iter(text)
                    .zip_longest(self.onig_regex.captures_iter(text))
                    .all(|elem| {
                        if let EitherOrBoth::Both(a, b) = elem {
                            b == a
                        } else {
                            false
                        }
                    }),
                "{:?}",
                self.fancy_regex
            );

            self.fancy_regex.captures_iter(text)
        }

        pub fn captures_iter_until<'r, 't>(
            &'r self,
            text: &'t str,
            _: Option<std::time::Instant>,
        ) -> CaptureMatches<'r, 't> {
            self.captures_iter(text)
        }

        pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> Matches<'r, 't> {
            assert!(
                self.fancy_regex
                    .find_iter(text)
                    .zip_longest(self.onig_regex.find_iter(text))
                    .all(|elem| {
                        if let EitherOrBoth::Both(a, b) = elem {
                            b == a
                        } else {
                            false
                        }
                    }),
                "{:?}",
                self.fancy_regex
            );

            self.fancy_regex.find_iter(text)
        }

        pub fn captures_len(&self) -> usize {
            let out = self.fancy_regex.captures_len();
            assert_eq!(
                out,
                self.onig_regex.captures_len(),
                "{:?}",
                self.fancy_regex
            );
            out
        }

        pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
            let out = self.fancy_regex.captures(text);
            let onig_out = self.onig_regex.captures(text);
            assert!(
                option_eq!(onig_out, out),
                "{:?}: Fancy: {:#?}, Onig: {:#?}",
                self.fancy_regex,
                out,
                onig_out
            );
            out
        }

        pub fn replace_all(&self, text: &str, replacement: &str) -> String {
            let out = self.fancy_regex.replace_all(text, replacement);
            assert_eq!(
                out,
                self.onig_regex.replace_all(text, replacement),
                "{:?}",
                self.fancy_regex
            );
            out
        }
    }
}

cfg_if::cfg_if! {
    if #[cfg(feature = "regex-all-test")] {
        use regex_impl_all as regex_impl;
    } else if #[cfg(feature = "regex-onig")] {
        use regex_impl_onig as regex_impl;
    } else {
        use regex_impl_fancy as regex_impl;
    }
}

#[cfg(all(test, feature = "regex-onig", not(feature = "regex-all-test")))]
mod tests {
    use super::Regex;

    #[test]
    fn a_start_over_the_retry_limit_is_no_match() {
        let regex = Regex::new("(a*)*b".into());
        let text = "a".repeat(40);
        assert!(!regex.is_match(&text));
        assert!(regex.captures(&text).is_none());
        assert_eq!(regex.captures_iter(&text).count(), 0);
        assert_eq!(regex.find_iter(&text).count(), 0);
        assert_eq!(regex.replace_all(&text, "x"), text);
        // the matches before and after the failure stay
        let around = format!("ab {} é b", text);
        assert_eq!(regex.find_iter(&around).count(), 2);
    }

    #[test]
    fn matches_and_replacements() {
        let spans = |regex: &str, text: &str| -> Vec<_> {
            Regex::new(regex.into()).find_iter(text).map(|m| (m.start(), m.end())).collect()
        };
        assert_eq!(spans(r"\d*", "a1b2"), [(0, 0), (1, 2), (3, 4)]);
        assert_eq!(spans(r"b|(?=,)", "ñb,ñ"), [(2, 3)]);
        assert_eq!(spans("", "ñ😀"), [(0, 0), (2, 2), (6, 6)]);
        assert_eq!(Regex::new("(é)(x)?".into()).replace_all("aéb", "$1$1-$2"), "aéé-b");
    }

    #[cfg(feature = "regex-onig")]
    #[test]
    fn a_long_text_gives_the_matches_of_its_paragraphs() {
        let line = "El niño (que vino. ayer) dijo: ¿Qué? y se fue... luego, 25 h. Después\n";
        let text = line.repeat(500);
        for regex in [
            r"(?=(?:\([^\)]*?[\.:][\s\u00A0])([^\)\r\n]*\)))",
            r"(?=(?:\b\p{L}+[.:!?…]+\s)([¡¿]*\p{Lu}))",
            r"(?=(?:\.\.\s+)(\p{Ll}))",
            r"(?<=[ ])\p{Lu}\p{L}*",
            r"\([\s\S]*?\)",
            r"luego|(?i)QUE",
            r".+",
            r"\d+",
            r"\bniño",
        ] {
            let regex = Regex::new(regex.into());
            let spans = |text: &str| -> Vec<_> {
                let groups = |c: super::Captures| -> Vec<_> {
                    c.iter().map(|m| m.map(|m| (m.start(), m.end()))).collect()
                };
                regex.captures_iter(text).map(groups).collect()
            };
            // two lines, because some matches look at the next one
            let first: Vec<_> = spans(&line.repeat(2)).into_iter().filter(|m| m[0].unwrap().0 < line.len()).collect();
            assert!(!first.is_empty(), "{:?}", regex);
            let found = spans(&text);
            for (i, line_start) in (0..text.len()).step_by(line.len()).enumerate().take(499) {
                let moved: Vec<Vec<_>> = first
                    .iter()
                    .map(|m| m.iter().map(|m| m.map(|(a, b)| (a + line_start, b + line_start))).collect())
                    .collect();
                assert_eq!(found[i * first.len()..(i + 1) * first.len()], moved[..], "{:?} {}", regex, i);
            }
        }
        // after a start over the retry limit too
        let text = format!("{} x{}y", "a".repeat(40), "x".repeat(2000));
        let regex = Regex::new("(a*)*b|x+y".into());
        let found: Vec<_> = regex.find_iter(&text).map(|m| (m.start(), m.end())).collect();
        assert_eq!(found, [(41, text.len())]);
    }
}
