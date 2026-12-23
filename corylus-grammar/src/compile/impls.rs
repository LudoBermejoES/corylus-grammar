use bimap::BiMap;
use fs_err::File;
use log::warn;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    io::{self, BufRead, BufReader},
    path::Path,
};

use crate::{
    rule::{
        disambiguation::PosFilter,
        engine::{
            composition::{GraphId, Matcher, PosMatcher, TextMatcher},
            Engine,
        },
        id::Category,
        DisambiguationRule, Rule,
    },
    rules::{Rules, RulesLangOptions},
    tokenizer::{
        chunk,
        multiword::{Multiword, MultiwordTagger, MultiwordTaggerFields},
        tag::{Tagger, TaggerLangOptions},
        Tokenizer, TokenizerLangOptions,
    },
    types::*,
    utils::{parallelism::MaybeParallelIterator, regex::Regex},
};

use super::{parse_structure::BuildInfo, Error};

impl Tagger {
    fn get_lines<S1: AsRef<Path>, S2: AsRef<Path>>(
        paths: &[S1],
        remove_paths: &[S2],
    ) -> std::io::Result<Vec<(String, String, String)>> {
        let mut output = Vec::new();
        let mut disallowed: Vec<String> = Vec::new();

        for path in remove_paths {
            if !path.as_ref().exists() {
                continue;
            }
            let file = File::open(path.as_ref())?;
            let reader = std::io::BufReader::new(file);

            for line in reader.lines() {
                let line = line?;
                if line.starts_with('#') {
                    continue;
                }

                disallowed.push(line.to_string());
            }
        }

        for path in paths {
            if !path.as_ref().exists() {
                continue;
            }
            let file = File::open(path.as_ref())?;
            let reader = std::io::BufReader::new(file);

            for line in reader.lines() {
                let line = line?;
                // comments may be indented
                let line = line.trim_start();
                // "#" is also a word of the English dictionary
                if (line.starts_with('#') && !line.starts_with("#\t")) || line.is_empty() {
                    continue;
                }

                if disallowed.iter().any(|x| x == line) {
                    continue;
                }

                let parts: Vec<_> = line.split('\t').collect();

                if parts.len() < 3 {
                    // tolerate malformed lines (e.g. word without tag)
                    log::warn!("skipping malformed dictionary line: {:?}", line);
                    continue;
                }

                let word = parts[0].to_string();
                let inflection = parts[1].to_string();
                let tag = parts[2].to_string();

                output.push((word, inflection, tag))
            }
        }

        Ok(output)
    }

    /// Creates a tagger from raw files.
    ///
    /// # Arguments
    /// * `paths`: Paths to files where each line contains the word, lemma and tag, respectively,
    /// separated by tabs, to be added to the tagger.
    /// * `remove_paths`: Paths to files where each line contains the word, lemma and tag, respectively,
    /// separated by tabs, to be removed from the tagger if present in the files from `paths`.
    pub(in crate::compile) fn from_dumps<S1: AsRef<Path>, S2: AsRef<Path>>(
        paths: &[S1],
        remove_paths: &[S2],
        lang_options: TaggerLangOptions,
    ) -> std::io::Result<Self> {
        let mut tag_store = HashSet::new();
        let mut word_store = HashSet::new();

        // add language specific special tags
        tag_store.extend(lang_options.extra_tags.iter().map(|x| x.as_str()));

        let lines = Tagger::get_lines(paths, remove_paths)?;

        let punct = "!\"#$%&\\'()*+,-./:;<=>?@[\\]^_`{|}~";
        for i in 0..punct.len() {
            word_store.insert(&punct[i..(i + 1)]);
        }

        for (word, inflection, tag) in lines.iter() {
            // some exported dictionaries contain inflection-only rows with
            // an empty surface form (e.g. crh); LT's loader ignores them
            if word.is_empty() {
                continue;
            }
            word_store.insert(word);
            if !inflection.is_empty() {
                word_store.insert(inflection);
            }
            tag_store.insert(tag);
        }

        // the empty string must not be part of any wordlist
        assert!(!word_store.contains(""));

        // word store ids should be consistent across runs
        let mut word_store: Vec<_> = word_store.into_iter().collect();
        word_store.sort_unstable();

        // add special empty string to wordlist, must be the first element to have id 0
        word_store.insert(0, "");

        // tag store ids should be consistent across runs
        let mut tag_store: Vec<String> = tag_store
            .into_iter()
            .map(|t| t.to_string())
            .collect();
        tag_store.sort_unstable();

        // add special part of speech tags, they must have ids starting from zero.
        // remove them first: if e.g. "UNKNOWN" is already a regular tag, naively
        // inserting would create a duplicate entry and break the BiMap (ids would
        // no longer be dense)
        let specials: Vec<_> = SpecialPos::iter().collect::<Vec<_>>();
        tag_store.retain(|tag| !specials.iter().any(|s| s == tag));
        for (i, special_pos) in SpecialPos::iter().enumerate() {
            tag_store.insert(i, special_pos.to_string());
        }

        let tag_store: BiMap<_, _> = tag_store
            .iter()
            .enumerate()
            .map(|(i, x)| (x.to_string(), PosIdInt::from_value_unchecked(i as u16)))
            .collect();

        let word_id = |word: &str| {
            let id = word_store.binary_search(&word).expect("every word is listed");
            WordIdInt::from_value_unchecked(id as u32)
        };
        let readings = lines
            .iter()
            .map(|(word, inflection, tag)| {
                let reading = (word_id(inflection), *tag_store.get_by_left(tag).unwrap());
                (word_id(word), reading)
            })
            .collect();

        Ok(Tagger::new(&word_store, readings, tag_store, lang_options))
    }
}

impl MultiwordTagger {
    pub(in crate::compile) fn from_dump<P: AsRef<Path>>(
        dump: P,
        info: &BuildInfo,
    ) -> Result<Self, io::Error> {
        let reader = BufReader::new(File::open(dump.as_ref())?);
        let mut phrases = Vec::new();

        // some languages declare a custom separator e.g. `#separatorRegExp=[\t;]`
        let mut separators: Vec<char> = vec!['\t'];

        for line in reader.lines() {
            let line = line?;

            // the separator declaration must be checked before comment stripping
            // (the line itself starts with '#')
            if let Some(rest) = line.trim().strip_prefix("#separatorRegExp=[") {
                if let Some(end) = rest.strip_suffix(']') {
                    // the declaration is a regex char class; translate `\t` to a tab
                    separators = end
                        .replace("\\t", "\t")
                        .chars()
                        .filter(|c| *c != '\\')
                        .collect();
                    if separators.is_empty() {
                        separators = vec!['\t'];
                    }
                    continue;
                }
            }

            // strip comments
            let line = &line[..line.find('#').unwrap_or_else(|| line.len())].trim();
            if line.is_empty() {
                continue;
            }

            // split at the first separator occurrence
            let split = separators
                .iter()
                .filter_map(|sep| line.find(*sep).map(|idx| (idx, *sep)))
                .min_by_key(|(idx, _)| *idx);

            let (word, pos) = match split {
                Some((idx, sep)) => (&line[..idx], &line[idx + sep.len_utf8()..]),
                None => {
                    log::warn!("skipping malformed multiword line: {:?}", line);
                    continue;
                }
            };

            let word: String = word.split_whitespace().collect::<Vec<_>>().join(" ");
            phrases.push((word, pos.trim().to_string()));
        }

        // like LanguageTool, a listed phrase may also be capitalized or in capitals
        let global = std::fs::read_to_string(dump.as_ref().with_file_name("unspelled.txt"))
            .unwrap_or_default();
        let mut unspelled: Vec<_> = global
            .lines()
            .flat_map(|phrase| [phrase.to_uppercase(), capitalize(phrase), phrase.to_string()])
            .collect();
        unspelled.sort_unstable();
        unspelled.dedup();

        // the settings of LT's English and Spanish HybridDisambiguator
        let lang = info.lang().trim();
        let replace_tags = lang == "en" || lang == "es";
        let pos_id = |pos: &str| info.tagger().id_tag(pos).to_owned_id();
        let multiword = |surface: String, lemma: &str, pos: &str| Multiword {
            surface,
            lemma: lemma.to_string(),
            first_pos: pos_id(pos),
            // "medio ambiente": a noun and an adjective that agrees with it
            next_pos: match pos.get(2..4) {
                Some(agreement) if replace_tags && pos.starts_with("NC") => {
                    pos_id(&format!("AQ0{}0", agreement))
                }
                _ => pos_id(pos),
            },
        };
        let mut multiwords = Vec::new();
        if replace_tags {
            // the phrase as listed wins over another one's capitalized form
            let mut by_surface = std::collections::BTreeMap::new();
            for (word, pos) in &phrases {
                by_surface.insert(word.clone(), (word.as_str(), pos.as_str()));
            }
            for (word, pos) in &phrases {
                for surface in [word.to_uppercase(), capitalize(word)] {
                    by_surface.entry(surface).or_insert((word.as_str(), pos.as_str()));
                }
            }
            for phrase in global.lines().filter(|_| lang == "es") {
                for surface in [phrase.to_string(), phrase.to_uppercase()] {
                    by_surface.entry(surface).or_insert((phrase, "NPCN000"));
                }
            }
            for (surface, (lemma, pos)) in by_surface {
                multiwords.push(multiword(surface, lemma, pos));
            }
        } else {
            for (word, pos) in &phrases {
                multiwords.push(multiword(word.clone(), word, pos));
            }
        }

        Ok((MultiwordTaggerFields {
            multiwords: multiwords.into_iter().collect(),
            replace_tags,
            unspelled: unspelled.into_iter().collect(),
            unspell_multiwords: info.lang().trim() == "en",
        })
        .into())
    }
}

/// If the regex is a pure alternation of literals (e.g. the generated
/// simple-replace rules), returns the matching word ids directly.
fn literal_alternation_set(
    regex: &crate::utils::regex::Regex,
    info: &BuildInfo,
) -> Option<DefaultHashSet<WordIdInt>> {
    let pattern = regex.as_str();

    // strip the full-match wrapper added by from_java_regex
    let inner = pattern
        .strip_prefix("^(?:")
        .and_then(|x| x.strip_suffix(")$"))?;

    if inner.is_empty() {
        return None;
    }

    // case-insensitive regexes were rewritten by `from_java_regex` into
    // single-char classes (e.g. `[wW][oO][rR][dD]`); undo that representation.
    // The classes may also be written by hand (`[Ii]t`), so the regex has the last word
    let lowercased: Option<Vec<String>> = inner
        .split('|')
        .map(|alt| {
            let mut word = String::new();
            let mut chars = alt.chars().peekable();

            while let Some(c) = chars.next() {
                match c {
                    '[' => {
                        // expect exactly two cased chars: lowercase + uppercase
                        let a = chars.next()?;
                        let b = chars.next()?;
                        if chars.next() != Some(']') || a.to_lowercase().next() != b.to_lowercase().next() {
                            return None;
                        }
                        word.push(a.to_lowercase().next()?);
                    }
                    ']' | '\\' | '.' | '^' | '$' | '?' | '*' | '+' | '(' | ')' | '{' | '}' => {
                        return None;
                    }
                    _ => word.push(c),
                }
            }

            if word.is_empty() {
                None
            } else {
                Some(word)
            }
        })
        .collect();

    let words = lowercased?;

    let mut set = DefaultHashSet::default();
    for word in words {
        for id in info.case_variants(&word) {
            let known = info.words().get(id.value() as usize);
            if known.map_or(false, |x| regex.is_match(x)) {
                set.insert(*id);
            }
        }
    }
    if std::env::var("CORYLUS_GRAMMAR_DEBUG_SETS").is_ok() {
        eprintln!("DEBUGSET literal_alternation set={:?}", set);
    }

    Some(set)
}

/// Upper-cases the first char of the string.
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

impl TextMatcher {
    pub(in crate::compile) fn new(matcher: Matcher, info: &mut BuildInfo) -> Self {
        // can not cache a matcher that depends on the graph
        let set = if matcher.graph_id().is_some() {
            None
        } else if let either::Right(regex) = &matcher.matcher {
            if std::env::var("CORYLUS_GRAMMAR_DEBUG_SETS").is_ok() {
                eprintln!("DEBUGSET matcher regex={:?}", regex.as_str());
            }
            let mut hasher = DefaultHasher::default();
            // raise it when the sets are computed in another way: the cache is kept on disk
            2u8.hash(&mut hasher);
            regex.hash(&mut hasher);
            matcher.negate.hash(&mut hasher);
            matcher.empty_always_false.hash(&mut hasher);
            let matcher_hash = hasher.finish();

            if let Some(set) = info.mut_regex_cache().get(&matcher_hash) {
                set.clone()
            } else if let Some(set) =
                // the listed words are what a negated matcher must reject
                (!matcher.negate).then(|| literal_alternation_set(&regex, info)).flatten()
            {
                // fast path: a pure alternation of literals resolves through the
                // word store directly instead of matching every word against the regex
                let set = if set.len() > 100 { None } else { Some(set) };
                info.mut_regex_cache().insert(matcher_hash, set.clone());
                set
            } else {
                let data: Vec<_> = info.words().iter().enumerate().collect();

                let set: DefaultHashSet<_> = data
                    .into_maybe_par_iter()
                    .filter_map(|(id, word)| {
                        if matcher.is_match(word, None, None) {
                            Some(WordIdInt::from_value_unchecked(id as u32))
                        } else {
                            None
                        }
                    })
                    .collect();

                // there are some regexes which match lots of strings
                // this cutoff is pretty arbitrary but without any threshold the size of some sets blows up
                // the vast majority of regexes matches less than 100 strings from manual inspection
                let set = if set.len() > 100 { None } else { Some(set) };
                info.mut_regex_cache().insert(matcher_hash, set.clone());
                set
            }
        } else {
            None
        };

        TextMatcher {
            matcher,
            set: set.map(std::sync::Arc::new),
        }
    }
}

impl PosMatcher {
    pub(in crate::compile) fn new(matcher: Matcher, info: &mut BuildInfo) -> Self {
        let mut mask = vec![false; info.tagger().tag_store().len()];

        for (word, id) in info.tagger().tag_store().iter() {
            mask[id.value() as usize] = matcher.is_match(word.as_str(), None, None);
        }

        PosMatcher { mask: mask.into() }
    }
}

impl Rules {
    pub(in crate::compile) fn from_xml<P: AsRef<Path>>(
        path: P,
        build_info: &mut BuildInfo,
        options: RulesLangOptions,
        filter_data: crate::rule::filter_data::FilterData,
    ) -> Self {
        let (rules, mut regex_rules) = super::parse_structure::read_rules(path);
        if std::env::var("CORYLUS_GRAMMAR_NO_REGEX_RULES").is_ok() {
            regex_rules = Vec::new();
        }
        let mut errors: HashMap<String, usize> = HashMap::new();

        let rules: Vec<_> = rules
            .into_iter()
            .filter_map(|x| match x {
                Ok((rule_structure, group, category)) => {
                    let category = category.expect("grammar rules must have category");
                    let id = Category::new(category.id.as_str());

                    let id = if let Some(group) = &group {
                        // LT reports the sub-rule id when the rule inside a
                        // group has its own id, otherwise the group id
                        match rule_structure.id.as_ref() {
                            Some(sub_id) => id.join(sub_id.as_str()).join(0),
                            None => id.join(group.id.as_str()).join(group.n),
                        }
                    } else {
                        id.join(
                            rule_structure
                                .id
                                .as_ref()
                                .expect("ID must be set if not in group."),
                        )
                        .join(0)
                    };

                    let number = |own: &Option<String>, of_group: Option<&String>| {
                        own.as_ref().or(of_group).and_then(|x| x.parse::<usize>().ok()).unwrap_or(0)
                    };
                    let previous = number(
                        &rule_structure.min_prev_matches,
                        group.as_ref().and_then(|g| g.min_prev_matches.as_ref()),
                    );
                    let distance = number(
                        &rule_structure.distance_tokens,
                        group.as_ref().and_then(|g| g.distance_tokens.as_ref()),
                    );
                    // 60 tokens per match is LT's `defaultMaxDistanceTokens`
                    let repetition = (previous > 0)
                        .then(|| (previous, if distance > 0 { distance } else { 60 * previous }));

                    let rule_on = match rule_structure.default.as_deref() {
                        Some("off") | Some("temp_off") => false,
                        Some("on") | None => true,
                        Some(x) => panic!("unknown `default` value: {}", x),
                    };

                    let group_on = match group.as_ref().and_then(|x| x.default.as_deref()) {
                        Some("off") | Some("temp_off") => false,
                        Some("on") | None => true,
                        Some(x) => panic!("unknown `default` value: {}", x),
                    };

                    // LT 6.x: rules tagged "picky" (on the rule or its
                    // group) are off at the default level, which is what
                    // the HTTP server runs
                    let picky_off = rule_structure
                        .tags
                        .as_deref()
                        .map(|x| x.split_whitespace().any(|t| t == "picky"))
                        .unwrap_or(false)
                        || group
                            .as_ref()
                            .and_then(|g| g.tags.as_deref())
                            .map(|x| x.split_whitespace().any(|t| t == "picky"))
                            .unwrap_or(false)
                        || category
                            .tags
                            .as_deref()
                            .map(|x| x.split_whitespace().any(|t| t == "picky"))
                            .unwrap_or(false);

                    let category_on = match category.default.as_deref() {
                        Some("off") | Some("temp_off") => false,
                        Some("on") | None => true,
                        Some(x) => panic!("unknown `default` value: {}", x),
                    };

                    let name = rule_structure.name.as_ref().map_or_else(
                        || {
                            let group = group.as_ref().expect("must have group if name not set");
                            group.name.clone()
                        },
                        |x| x.clone(),
                    );

                    let rid_for_errors = rule_structure
                        .id
                        .clone()
                        .or_else(|| group.as_ref().map(|g| g.id.clone()))
                        .unwrap_or_default();
                    match Rule::from_rule_structure(rule_structure, build_info) {
                        Ok(mut rule) => {
                            if (options.ids.is_empty()
                                || options.ids.iter().any(|x| x.is_match(&id)))
                                && !options.ignore_ids.iter().any(|x| x.is_match(&id))
                            {
                                rule.id = id;
                                rule.name = name;
                                rule.repetition = repetition;
                                rule.category_name = category.name;
                                rule.category_type = category.kind;
                                let on = category_on && group_on && rule_on;
                                rule.picky = picky_off && on;
                                rule.enabled = on && !picky_off;
                                Some(rule)
                            } else {
                                None
                            }
                        }
                        Err(x) => {
                            *errors.entry(format!("[Rule:{}] {}", rid_for_errors, x)).or_insert(0) += 1;
                            None
                        }
                    }
                }
                Err(x) => {
                    *errors.entry(format!("[Structure] {}", x)).or_insert(0) += 1;
                    None
                }
            })
            .collect();

        // the compiled rule also applies the filter of a <regexp> rule
        let compiled: std::collections::HashSet<_> = rules.iter().map(|x| x.id.to_string()).collect();
        regex_rules.retain(|x| !compiled.contains(&x.source));

        if !errors.is_empty() {
            let mut errors: Vec<(String, usize)> = errors.into_iter().collect();
            errors.sort_by_key(|x| -(x.1 as i32));

            warn!(
                "Errors constructing Rules: {:#?}",
                &errors
                    .iter()
                    .map(|(message, number)| format!("{} (n={})", message, number))
                    .collect::<Vec<_>>()
            );
        }

        Rules {
            rules,
            synth: build_info.synthesizer().cloned(),
            filter_data,
            builtin_lang: None,
            regex_rules,
            american: Vec::new(),
        }
    }
}

impl Tokenizer {
    pub(in crate::compile) fn from_xml<P: AsRef<Path>>(
        path: P,
        build_info: &mut BuildInfo,
        chunker: Option<chunk::Chunker>,
        multiword_tagger: Option<MultiwordTagger>,
        sentencizer: crate::segment::Rules,
        lang_options: TokenizerLangOptions,
    ) -> Result<Self, Error> {
        let rules = super::parse_structure::read_disambiguation_rules(path);
        let mut error = None;

        let rules: Vec<_> = rules
            .into_iter()
            .filter_map(|x| match x {
                Ok((rule_structure, group, _)) => {
                    let id = Category::new("DISAMBIGUATION");

                    let id = if let Some(group) = &group {
                        id.join(group.id.as_str()).join(group.n)
                    } else {
                        id.join(
                            rule_structure
                                .id
                                .as_ref()
                                .expect("ID must be set if not in group."),
                        )
                        .join(0)
                    };

                    match DisambiguationRule::from_rule_structure(rule_structure, build_info) {
                        Ok(mut rule) => {
                            if error.is_none()
                                && (lang_options.ids.is_empty()
                                    || lang_options.ids.iter().any(|x| x.is_match(&id)))
                                && !lang_options.ignore_ids.iter().any(|x| x.is_match(&id))
                            {
                                rule.id = id;

                                Some(rule)
                            } else {
                                None
                            }
                        }
                        Err(x) => {
                            if error.is_none() {
                                error = Some(format!("[Rule] {}", x));
                            }
                            None
                        }
                    }
                }
                Err(x) => {
                    if error.is_none() {
                        error = Some(format!("[Structure] {}", x));
                    }
                    None
                }
            })
            .collect();

        if let Some(x) = error {
            if lang_options.allow_errors {
                warn!("Error constructing Disambiguator: {}", x)
            } else {
                return Err(Error::Unexpected(format!(
                    "Error constructing Disambiguator: {}",
                    x
                )));
            }
        }

        Ok(Tokenizer {
            tagger: build_info.tagger().clone(),
            sentencizer,
            chunker,
            multiword_tagger,
            rules,
            lang_options,
        })
    }
}

#[derive(Deserialize)]
struct ModelData {
    outcome_labels: Vec<String>,
    // ordered: the position of each entry goes into the compiled model
    pmap: std::collections::BTreeMap<String, ContextData>,
}

#[derive(Serialize, Deserialize)]
pub(in crate::compile) struct ContextData {
    parameters: Vec<f32>,
    outcomes: Vec<usize>,
}

impl From<ModelData> for chunk::Model {
    fn from(data: ModelData) -> Self {
        let mut outcomes: Vec<usize> = Vec::new();
        let mut parameters: Vec<f32> = Vec::new();

        let pmap = data
            .pmap
            .into_iter()
            .map(|(key, value)| {
                assert_eq!(value.outcomes.len(), value.parameters.len());

                let offset = outcomes.len();
                let length = value.outcomes.len();

                outcomes.extend(value.outcomes);
                parameters.extend(value.parameters);

                (chunk::hash::hash_str(&key), (offset, length))
            })
            .collect::<DefaultHashMap<_, _>>();

        chunk::Model {
            outcome_labels: data.outcome_labels,
            outcomes,
            parameters,
            pmap,
        }
    }
}

impl chunk::Chunker {
    pub(in crate::compile) fn from_json<R: std::io::Read>(
        reader: R,
    ) -> Result<chunk::Chunker, serde_json::Error> {
        #[derive(Deserialize)]
        struct ChunkData {
            token_model: ModelData,
            pos_model: ModelData,
            pos_tagdict: DefaultHashMap<String, Vec<String>>,
            chunk_model: ModelData,
        }

        let chunk_data: ChunkData = serde_json::from_reader(reader)?;
        Ok(chunk::Chunker {
            token_model: chunk::MaxentTokenizer {
                model: chunk_data.token_model.into(),
            },
            pos_model: chunk::MaxentPosTagger {
                model: chunk_data.pos_model.into(),
                tagdict: chunk_data.pos_tagdict,
            },
            chunk_model: chunk::MaxentChunker {
                model: chunk_data.chunk_model.into(),
            },
        })
    }
}

impl PosFilter {
    pub(in crate::compile) fn new(matcher: PosMatcher) -> Self {
        PosFilter { matcher }
    }
}

impl Regex {
    pub(in crate::compile) fn from_java_regex(
        java_regex_str: &str,
        full_match: bool,
        case_sensitive: bool,
    ) -> Result<Self, Error> {
        let regex_string =
            super::utils::from_java_regex(java_regex_str, case_sensitive, full_match)?;

        let regex = Regex::new(regex_string);
        if let Err(error) = regex.try_compile() {
            return Err(Error::Regex(error));
        }

        Ok(regex)
    }
}

impl Engine {
    pub(in crate::compile) fn to_graph_id(&self, id: usize) -> Result<GraphId, Error> {
        let mut id = GraphId(id);

        let map = match &self {
            Engine::Token(engine) => &engine.composition.id_to_idx,
            Engine::Text(_, id_to_idx) => &id_to_idx,
        };

        let max_id = *map
            .keys()
            .max()
            .ok_or_else(|| Error::Unexpected("graph is empty".into()))?;

        // ideally this should throw an error but LT is more lenient than corylus-grammar
        if !map.contains_key(&id) {
            id = max_id;
        }

        Ok(id)
    }
}

mod composition {
    use super::*;
    use crate::{
        rule::engine::composition::{
            AndAtom, Atom, Composition, FalseAtom, GraphId, NotAtom, OffsetAtom, OrAtom, Part,
            Quantifier, TrueAtom,
        },
        utils::regex::Regex,
    };

    impl Matcher {
        pub(in crate::compile) fn new_regex(
            regex: Regex,
            negate: bool,
            empty_always_false: bool,
        ) -> Self {
            Matcher {
                matcher: either::Right(regex),
                negate,
                case_sensitive: true, // handled by regex, should maybe be an option
                empty_always_false,
                sub_transform: None,
            }
        }

        pub(in crate::compile) fn new_string(
            string_or_idx: either::Either<String, GraphId>,
            negate: bool,
            case_sensitive: bool,
            empty_always_false: bool,
        ) -> Self {
            Matcher {
                matcher: either::Left(string_or_idx),
                negate,
                case_sensitive,
                empty_always_false,
                sub_transform: None,
            }
        }

        pub(in crate::compile) fn graph_id(&self) -> Option<GraphId> {
            if let either::Left(either::Right(id)) = &self.matcher {
                Some(*id)
            } else {
                None
            }
        }
    }

    impl Quantifier {
        pub(in crate::compile) fn new(min: usize, max: usize) -> Self {
            assert!(max >= min);
            Quantifier { min, max }
        }
    }

    impl AndAtom {
        pub(in crate::compile) fn and(atoms: Vec<Atom>) -> Atom {
            let mut atoms: Vec<_> = atoms
                .into_iter()
                .filter(|x| !matches!(x, Atom::TrueAtom { .. }))
                .collect();

            if atoms.is_empty() {
                (TrueAtom {}).into()
            } else if atoms.len() == 1 {
                atoms.remove(0)
            } else {
                (AndAtom { atoms }).into()
            }
        }
    }

    impl OrAtom {
        pub(in crate::compile) fn or(atoms: Vec<Atom>) -> Atom {
            let mut atoms: Vec<_> = atoms
                .into_iter()
                .filter(|x| !matches!(x, Atom::FalseAtom { .. }))
                .collect();

            if atoms.is_empty() {
                (FalseAtom {}).into()
            } else if atoms.len() == 1 {
                atoms.remove(0)
            } else {
                (OrAtom { atoms }).into()
            }
        }
    }

    impl NotAtom {
        pub(in crate::compile) fn not(atom: Atom) -> Atom {
            match atom {
                Atom::TrueAtom { .. } => FalseAtom::default().into(),
                Atom::FalseAtom { .. } => TrueAtom::default().into(),
                x => (NotAtom { atom: Box::new(x) }).into(),
            }
        }
    }

    impl OffsetAtom {
        pub(in crate::compile) fn new(atom: Atom, offset: isize) -> Self {
            OffsetAtom {
                atom: Box::new(atom),
                offset,
            }
        }
    }

    impl Composition {
        pub(in crate::compile) fn new(parts: Vec<Part>) -> Result<Self, Error> {
            let mut id_to_idx = DefaultHashMap::default();
            id_to_idx.insert(GraphId(0), 0);
            let mut current_id = 1;

            for (i, part) in parts.iter().enumerate() {
                if part.visible {
                    id_to_idx.insert(GraphId(current_id), i + 1);
                    current_id += 1;
                }
            }

            Ok(Composition {
                parts,
                id_to_idx,
            })
        }
    }
}

pub(in crate::compile) mod filters {
    use super::Error;
    use std::collections::HashMap;

    use crate::{filter::*, rule::engine::Engine, utils::regex::Regex};

    trait FromArgs: Sized {
        fn from_args(args: HashMap<String, String>, engine: &Engine) -> Result<Self, Error>;
    }

    impl FromArgs for NoDisambiguationEnglishPartialPosTagFilter {
        fn from_args(args: HashMap<String, String>, engine: &Engine) -> Result<Self, Error> {
            if args.contains_key("negate_postag") {
                panic!("negate_postag not supported in NoDisambiguationEnglishPartialPosTagFilter");
            }

            Ok(NoDisambiguationEnglishPartialPosTagFilter {
                id: engine.to_graph_id(args
                    .get("no")
                    .ok_or_else(|| {
                        Error::Unexpected(
                            "NoDisambiguationEnglishPartialPosTagFilter must have `no` argument"
                                .into(),
                        )
                    })?
                    .parse::<usize>()?)?,
                regexp: Regex::from_java_regex(
                    &args.get("regexp").ok_or_else(|| {
                        Error::Unexpected(
                        "NoDisambiguationEnglishPartialPosTagFilter must have `regexp` argument"
                            .into(),
                    )
                    })?,
                    true,
                    true,
                )?,
                postag_regexp: Regex::from_java_regex(
                    &args.get("postag_regexp").ok_or_else(|| {
                        Error::Unexpected(
                        "NoDisambiguationEnglishPartialPosTagFilter must have `postag_regexp` argument"
                            .into(),
                    )
                    })?,
                    true,
                    true,
                )?,
                negate_postag: args.get("negate_postag").map_or(false, |x| x == "yes"),
            })
        }
    }

    pub(in crate::compile) fn get_filter(
        name: &str,
        args: HashMap<String, String>,
        engine: &Engine,
    ) -> Result<Filter, Error> {
        match name {
            "NoDisambiguationEnglishPartialPosTagFilter" => {
                Ok(NoDisambiguationEnglishPartialPosTagFilter::from_args(args, engine)?.into())
            }
            "IsEnglishWordFilter" => {
                let mut ids = Vec::new();
                for pos in args
                    .get("formPositions")
                    .ok_or_else(|| {
                        Error::Unexpected("IsEnglishWordFilter must have `formPositions` argument".into())
                    })?
                    .split(',')
                {
                    ids.push(engine.to_graph_id(pos.trim().parse::<usize>().map_err(|_| {
                        Error::Unexpected("invalid formPositions in IsEnglishWordFilter".into())
                    })?)?);
                }
                Ok(crate::filter::Filter::IsEnglishWordFilter(
                    crate::filter::IsEnglishWordFilter { ids },
                ))
            }
            _ => Err(Error::Unexpected(format!("unsupported filter {}", name))),
        }
    }
}
