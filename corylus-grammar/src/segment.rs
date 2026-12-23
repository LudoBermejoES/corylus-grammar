//! Sentence segmentation from SRX rules. Adapted from the `srx` crate 0.1.4 (MIT OR Apache-2.0),
//! which compiles with the `regex` crate and silently drops the rules that need lookarounds.

use crate::utils::{clock::Clock, regex::Regex};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Rule {
    regex: Regex,
    /// Capture group that starts where the text would be cut.
    group: usize,
    do_break: bool,
}

/// The rules of one language, in order: the first one to match a position decides it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Rules {
    rules: Vec<Rule>,
}

impl Rules {
    /// Incomplete when `clock` runs out.
    pub(crate) fn split_ranges(&self, text: &str, clock: &Clock) -> Vec<Range<usize>> {
        let mut breaks: Vec<Option<bool>> = vec![None; text.len()];

        for rule in &self.rules {
            if clock.over() {
                break;
            }
            for captures in rule.regex.captures_iter_until(text, clock.deadline) {
                if let Some(cut) = captures.get(rule.group) {
                    if let Some(decision @ None) = breaks.get_mut(cut.start()) {
                        *decision = Some(rule.do_break);
                    }
                }
            }
        }

        let mut segments = Vec::new();
        let mut start = 0;
        for (i, _) in text.char_indices() {
            if breaks[i] == Some(true) {
                segments.push(start..i);
                start = i;
            }
        }
        if start < text.len() {
            segments.push(start..text.len());
        }
        segments
    }
}

#[cfg(feature = "compile")]
mod from_xml {
    use super::{Regex, Rule, Rules};
    use log::warn;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Srx {
        header: Header,
        body: Body,
    }
    #[derive(Deserialize)]
    struct Header {
        cascade: String,
    }
    #[derive(Deserialize)]
    struct Body {
        languagerules: LanguageRules,
        maprules: MapRules,
    }
    #[derive(Deserialize)]
    struct LanguageRules {
        #[serde(rename = "languagerule")]
        rules: Vec<LanguageRule>,
    }
    #[derive(Deserialize)]
    struct LanguageRule {
        #[serde(rename = "languagerulename")]
        name: String,
        #[serde(rename = "rule")]
        rules: Vec<XmlRule>,
    }
    #[derive(Deserialize)]
    struct XmlRule {
        #[serde(rename = "break")]
        do_break: String,
        beforebreak: Option<String>,
        afterbreak: Option<String>,
    }
    #[derive(Deserialize)]
    struct MapRules {
        #[serde(rename = "languagemap")]
        maps: Vec<LanguageMap>,
    }
    #[derive(Deserialize)]
    struct LanguageMap {
        #[serde(rename = "languagepattern")]
        pattern: String,
        #[serde(rename = "languagerulename")]
        name: String,
    }

    fn compile(pattern: String) -> Option<Regex> {
        // Oniguruma has no `u` flag (it always matches Unicode) and reads Java's `\h` as a
        // hex digit and `\v` as the vertical tab only
        let regex = Regex::new(
            pattern
                .replace("(?iu)", "(?i)")
                .replace(r"\h", r"[ \t\u00A0\u1680\u180E\u2000-\u200A\u202F\u205F\u3000]")
                .replace(r"\v", r"[\n\x0B\f\r\u0085\u2028\u2029]"),
        );
        match regex.try_compile() {
            Ok(()) => Some(regex),
            Err(error) => {
                warn!("segmentation rule dropped, '{}': {}", regex.as_str(), error);
                None
            }
        }
    }

    fn rule(before: &str, after: &str, do_break: bool) -> Option<Rule> {
        // a lookahead around the whole rule finds overlapping matches, as Java does
        let regex = compile(format!("(?=(?:{})({}))", before, after))?;
        // the group after those of `before`; subtracting `after`'s own count also cancels
        // whether a backend counts the whole match
        let group = regex.captures_len() - compile(after.to_string())?.captures_len();
        Some(Rule {
            regex,
            group,
            do_break,
        })
    }

    impl Rules {
        /// The rules that apply to `lang_code`, out of an SRX document.
        pub(crate) fn from_xml(xml: &str, lang_code: &str) -> Result<Self, serde_xml_rs::Error> {
            let srx: Srx = serde_xml_rs::from_str(xml)?;
            let mut rules = Vec::new();

            for map in &srx.body.maprules.maps {
                let applies = compile(format!("^(?:{})$", map.pattern))
                    .map_or(false, |regex| regex.is_match(lang_code));
                if !applies {
                    continue;
                }
                for language in &srx.body.languagerules.rules {
                    if language.name == map.name {
                        rules.extend(language.rules.iter().filter_map(|x| {
                            rule(
                                x.beforebreak.as_deref().unwrap_or(""),
                                x.afterbreak.as_deref().unwrap_or(""),
                                x.do_break == "yes",
                            )
                        }));
                    }
                }
                if srx.header.cascade != "yes" {
                    break;
                }
            }

            Ok(Rules { rules })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::Rules;

        #[test]
        fn java_horizontal_and_vertical_space_classes() {
            for pattern in &[r"^a\hb$", r"^a[\h,]b$", r"^a\vb$"] {
                let gap = if pattern.contains('v') { "a\u{2028}b" } else { "a\u{a0}b" };
                assert!(super::compile(pattern.to_string()).unwrap().is_match(gap));
                assert!(!super::compile(pattern.to_string()).unwrap().is_match("a1b"));
            }
        }

        #[test]
        fn lookaheads_and_overlapping_matches_work() {
            let xml = r#"<srx><header cascade="yes"/><body>
                <languagerules><languagerule languagerulename="all">
                    <rule break="no"><beforebreak>\b(?!on)\p{L}{2}\.[\x20]</beforebreak></rule>
                    <rule break="yes"><beforebreak>\.[\x20]</beforebreak></rule>
                </languagerule></languagerules>
                <maprules><languagemap languagepattern="(?!ru).*" languagerulename="all"/></maprules>
            </body></srx>"#;
            let rules = Rules::from_xml(xml, "en_US").unwrap();
            let text = "Go on. See vs. them.";
            let sentences: Vec<_> = rules
                .split_ranges(text, &crate::utils::clock::ENDLESS)
                .into_iter()
                .map(|range| &text[range])
                .collect();
            assert_eq!(sentences, ["Go on. ", "See vs. them."]);
        }
    }
}
