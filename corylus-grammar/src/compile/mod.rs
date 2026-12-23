//! Creates the corylus-grammar binaries from a *build directory*. Usage information in /build/README.md.

use fs::File;
use fs_err as fs;

use std::{
    hash::{Hash, Hasher},
    io::{self, BufReader, BufWriter},
    num::ParseIntError,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    rules::Rules,
    tokenizer::{chunk::Chunker, multiword::MultiwordTagger, tag::Tagger, Tokenizer},
    types::DefaultHasher,
};
use log::info;

use self::parse_structure::{BuildInfo, RegexCache};
use thiserror::Error;

mod drop_audit;
mod impls;

/// Debug helper exposing failing rule XML.
mod parse_structure;
mod structure;
mod utils;

struct BuildFilePaths {
    lang_code_path: PathBuf,
    tag_paths: Vec<PathBuf>,
    tag_remove_paths: Vec<PathBuf>,
    chunker_path: PathBuf,
    disambiguation_path: PathBuf,
    grammar_path: PathBuf,
    multiword_tag_path: PathBuf,
    regex_cache_path: PathBuf,
    srx_path: PathBuf,
    synth_dump_path: PathBuf,
    do_not_synthesize_path: PathBuf,
    speller_wordlist_path: PathBuf,
    multitoken_list_path: PathBuf,
    confusion_pairs_path: PathBuf,
}

impl BuildFilePaths {
    fn new<P: AsRef<Path>>(build_dir: P) -> Self {
        let p = build_dir.as_ref();
        BuildFilePaths {
            lang_code_path: p.join("lang_code.txt"),
            tag_paths: vec![p.join("tags/output.dump"), p.join("tags/added.txt")],
            tag_remove_paths: vec![p.join("tags/removed.txt")],
            chunker_path: p.join("chunker.json"),
            disambiguation_path: p.join("disambiguation.xml"),
            grammar_path: p.join("grammar.xml"),
            multiword_tag_path: p.join("tags/multiwords.txt"),
            regex_cache_path: p.join("regex_cache.bin"),
            srx_path: p.join("segment.srx"),
            synth_dump_path: p.join("tags/synth.dump"),
            do_not_synthesize_path: p.join("tags/do-not-synthesize.txt"),
            speller_wordlist_path: p.join("filters/speller.txt"),
            multitoken_list_path: p.join("filters/multitoken.txt"),
            confusion_pairs_path: p.join("filters/confusion_pairs.txt"),
        }
    }
}

#[derive(Error, Debug)]
#[allow(missing_docs)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Serialization(#[from] bincode::Error),
    #[error(transparent)]
    LibraryError(#[from] crate::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Srx(#[from] serde_xml_rs::Error),
    #[error("language options do not exist for '{lang_code}'")]
    LanguageOptionsDoNotExist { lang_code: String },
    #[error(transparent)]
    RegexSyntax(#[from] regex_syntax::ast::Error),
    #[error("regex compilation error: {0}")]
    Regex(Box<dyn std::error::Error + Send + Sync + 'static>),
    #[error("unexpected condition: {0}")]
    Unexpected(String),
    #[error("feature not implemented: {0}")]
    Unimplemented(String),
    #[error(transparent)]
    ParseError(#[from] ParseIntError),
    #[error("unknown error: {0}")]
    Other(#[from] Box<dyn std::error::Error + Send + Sync + 'static>),
}

/// Writes two files beside their destinations and renames them over these once
/// `write` succeeds: a loaded checker maps its binary, and truncating that in place
/// would kill the process.
#[doc(hidden)]
pub fn write_then_rename(
    destinations: [&Path; 2],
    write: impl FnOnce(&mut BufWriter<File>, &mut BufWriter<File>) -> Result<(), Error>,
) -> Result<(), Error> {
    let temporary = destinations.map(|path| {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{}.tmp", std::process::id()));
        PathBuf::from(name)
    });
    let written = (|| {
        let mut first = BufWriter::new(File::create(&temporary[0])?);
        let mut second = BufWriter::new(File::create(&temporary[1])?);
        write(&mut first, &mut second)?;
        io::Write::flush(&mut first)?;
        io::Write::flush(&mut second)?;
        for (from, to) in temporary.iter().zip(&destinations) {
            fs::rename(from, to)?;
        }
        Ok(())
    })();
    if written.is_err() {
        for path in &temporary {
            // already renamed or never created
            let _ = fs::remove_file(path);
        }
    }
    written
}

/// Compiles the binaries from a build directory.
pub fn compile(
    build_dir: impl AsRef<Path>,
    rules_dest: impl io::Write,
    tokenizer_dest: impl io::Write,
) -> Result<(), Error> {
    let paths = BuildFilePaths::new(&build_dir);

    let lang_code = fs::read_to_string(paths.lang_code_path)?;

    let tokenizer_lang_options = utils::tokenizer_lang_options(&lang_code).ok_or_else(|| {
        Error::LanguageOptionsDoNotExist {
            lang_code: lang_code.clone(),
        }
    })?;

    let rules_lang_options =
        utils::rules_lang_options(&lang_code).ok_or_else(|| Error::LanguageOptionsDoNotExist {
            lang_code: lang_code.clone(),
        })?;

    let tagger_lang_options =
        utils::tagger_lang_options(&lang_code).ok_or_else(|| Error::LanguageOptionsDoNotExist {
            lang_code: lang_code.clone(),
        })?;

    info!("Creating tagger.");
    let mut tagger = Tagger::from_dumps(
        &paths.tag_paths,
        &paths.tag_remove_paths,
        tagger_lang_options,
    )?;

    if let Ok(words) = fs::read_to_string(build_dir.as_ref().join("filters/english_words.txt")) {
        let mut words: Vec<_> = words.lines().collect();
        words.sort_unstable();
        words.dedup();
        tagger.english_words = words.into_iter().collect();
    }

    let mut hasher = DefaultHasher::default();
    // bump when the semantics of set construction change (e.g. the
    // case-sensitive literal set fix) so stale caches are rejected even
    // against an unchanged word store — probed: en CAPITALIZATION was
    // silently killed by an old-semantics cached set for `Day|DAY`
    const CACHE_SEMANTICS_VERSION: u64 = 2;
    hasher.write_u64(CACHE_SEMANTICS_VERSION);
    let word_store: Vec<_> = tagger.word_store().iter().map(|(id, w)| (w, id)).collect();
    word_store.hash(&mut hasher);
    let word_store_hash = hasher.finish();

    let regex_cache = if let Ok(file) = File::open(&paths.regex_cache_path) {
        let cache: RegexCache = bincode::deserialize_from(BufReader::new(file))?;
        if *cache.word_hash() == word_store_hash {
            info!(
                "Regex cache at {} is valid.",
                paths.regex_cache_path.display()
            );
            cache
        } else {
            info!("Regex cache was provided but is not valid. Rebuilding.");
            RegexCache::new(word_store_hash)
        }
    } else {
        info!(
            "No regex cache provided. Building and writing to {}.",
            paths.regex_cache_path.display()
        );
        RegexCache::new(word_store_hash)
    };

    let mut build_info = BuildInfo::new(Arc::new(tagger), regex_cache);
    build_info.set_lang(lang_code.clone());

    // auxiliary data for the ported Java rule filters
    let filter_data = build_filter_data(&BuildFilePaths::new(&build_dir), lang_code.trim());

    // build the morphological synthesizer (used to inflect lemmas in suggestions)
    // from the synth dictionary dump and the manual addition / removal lists
    let synth_kind = match lang_code.trim() {
        "en" => crate::rule::synthesizer::SynthesizerKind::English,
        _ => crate::rule::synthesizer::SynthesizerKind::Default,
    };
    let synthesizer = crate::rule::synthesizer::from_dumps(
        &paths.synth_dump_path,
        &[
            paths.tag_paths[1].clone(),
            paths.tag_remove_paths[0].clone(),
            paths.do_not_synthesize_path.clone(),
        ],
        synth_kind,
    );

    if synthesizer.is_empty() {
        info!(
            "No synthesis dictionary found at {}. `match` elements with a `postag` \
             will fall back to the plain token text.",
            paths.synth_dump_path.display()
        );
    } else {
        info!("Built morphological synthesizer.");
    }

    build_info.set_synthesizer(Some(Arc::new(synthesizer)));
    let chunker = if paths.chunker_path.exists() {
        info!("{} exists. Building chunker.", paths.chunker_path.display());
        let reader = BufReader::new(File::open(paths.chunker_path)?);
        let chunker = Chunker::from_json(reader)?;
        Some(chunker)
    } else {
        None
    };
    let multiword_tagger = if paths.multiword_tag_path.exists() {
        info!(
            "{} exists. Building multiword tagger.",
            paths.multiword_tag_path.display()
        );
        Some(MultiwordTagger::from_dump(
            paths.multiword_tag_path,
            &build_info,
        )?)
    } else {
        None
    };

    info!("Creating tokenizer.");
    let tokenizer = Tokenizer::from_xml(
        &paths.disambiguation_path,
        &mut build_info,
        chunker,
        multiword_tagger,
        crate::segment::Rules::from_xml(
            &adapt_srx(&fs::read_to_string(&paths.srx_path)?),
            // LT's default: a blank line ends the sentence, a single line break does not
            &format!("{}_two", lang_code.trim()),
        )?,
        tokenizer_lang_options,
    )?;
    tokenizer.to_writer(tokenizer_dest)?;

    build_info.set_lang(lang_code.clone());
    info!("Creating grammar rules.");
    let rules = Rules::from_xml(&paths.grammar_path, &mut build_info, rules_lang_options, filter_data);
    rules.to_writer(rules_dest)?;

    // we need to write the regex cache after building the rules, otherwise it isn't fully populated
    let f = BufWriter::new(File::create(&paths.regex_cache_path)?);
    bincode::serialize_into(f, build_info.mut_regex_cache())?;

    Ok(())
}

/// Builds the [FilterData] (speller, multitoken table, confusion pairs,
/// compound parts) from the optional `filters/` files of the build dir.
fn build_filter_data(
    paths: &BuildFilePaths,
    lang_code: &str,
) -> crate::rule::filter_data::FilterData {
    use crate::rule::filter_data::*;
    use std::collections::{BTreeMap, HashMap};

    let mut data = FilterData {
        multitoken_speller_check: matches!(lang_code, "en"),
        ..Default::default()
    };

    // speller word list -> FST
    if paths.speller_wordlist_path.exists() {
        let text = fs::read_to_string(&paths.speller_wordlist_path).unwrap_or_default();
        let mut forms: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if seen.insert(line.to_string()) {
                forms.push(line.to_string());
            }
        }

        // optional frequency table (morfologik's 0..=25 rank per form)
        let mut freq_by_form: HashMap<String, u8> = HashMap::new();
        let freq_path = paths.speller_wordlist_path.with_file_name("freq.txt");
        if freq_path.exists() {
            if let Ok(text) = fs::read_to_string(&freq_path) {
                for line in text.lines() {
                    let mut it = line.splitn(2, '\t');
                    let form = it.next().unwrap_or("").trim();
                    let freq: u8 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
                    if !form.is_empty() {
                        // 0 is left for words of the plain-text lists: LT ranks
                        // them behind a dictionary word of the lowest frequency
                        freq_by_form.insert(form.to_string(), freq.min(25) + 1);
                    }
                }
            }
        }

        // group all original-cased forms under the lookup key (the
        // lowercased form). LT dictionaries
        // keep one entry per original-cased word with its own data column
        // ('pero' freq 17 vs 'Pero' freq 0), so frequencies are stored per
        // VARIANT in a parallel vector and the map value packs
        // (first_index << 10) | (variant_count << 5).
        // es and en search the words as they are written: one map is enough
        let mut cased = Vec::new();
        if matches!(lang_code.trim(), "es" | "en") {
            forms.sort();
            let entries = forms.iter().map(|f| {
                (f.as_bytes(), u64::from(freq_by_form.get(f).copied().unwrap_or(0)))
            });
            cased = fst::Map::from_iter(entries)
                .map(|map| map.into_fst().into_inner())
                .expect("forms are sorted and unique");
            forms.clear();
        }
        let mut keyed: Vec<(String, usize, u8)> = forms
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (f.to_lowercase(), i, 0u8)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0));

        // regroup so all variants of a key are CONTIGUOUS in the forms
        // vector (the map value packs first_index << 10 | count << 5 and
        // lookups slice forms[first..first+count])
        let mut grouped_forms: Vec<String> = Vec::with_capacity(forms.len());
        let mut grouped_freqs: Vec<u8> = Vec::with_capacity(forms.len());
        let mut builder = fst::MapBuilder::memory();
        let mut i = 0usize;
        while i < keyed.len() {
            let key = &keyed[i].0;
            let mut j = i;
            while j < keyed.len() && keyed[j].0 == *key {
                j += 1;
            }
            let count = (j - i) as u64;
            let first = grouped_forms.len() as u64;
            for entry in &keyed[i..j] {
                let form = forms[entry.1].clone();
                grouped_freqs.push(freq_by_form.get(&form).copied().unwrap_or(0));
                grouped_forms.push(form);
            }
            // single-character keys that only exist as uppercase forms are
            // junk from the merged wordlists (run-on splits would propose
            // "cas X"); real single-char words (es 'o') have a lowercase
            // dictionary form
            let single_upper_only = key.chars().count() == 1
                && keyed[i..j]
                    .iter()
                    .all(|(_, idx, _)| forms[*idx].chars().next().map_or(false, |c| c.is_uppercase()));
            if !single_upper_only {
                let _ = builder.insert(key.as_bytes(), (first << 10) | (count << 5));
            }
            i = j;
        }
        data.speller = Some(SpellerDict {
            map_bytes: builder.into_inner().unwrap_or_default().into(),
            forms: grouped_forms.into_iter().collect(),
            freqs: grouped_freqs.into(),
            cased: cased.into(),
            eq_pairs: Vec::new(),
            rp_pairs: Vec::new(),
            ignore_diacritics: false,
        });
    }

    // multitoken suggestion list
    if paths.multitoken_list_path.exists() {
        let text = fs::read_to_string(&paths.multitoken_list_path).unwrap_or_default();
        let mut suggester = MultitokenSuggester::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim().to_string();
            if line.is_empty() {
                continue;
            }
            let key = MultitokenSuggester::normalize_key(&line);
            if !key.contains(' ') {
                // one-token suggestions are provided by other rules
                continue;
            }
            let first_char = key.chars().next().unwrap_or(' ');
            let no_spaces = key.replace(' ', "");
            let by_char = suggester.by_char.entry(first_char).or_default();
            for forms in [
                by_char.entry(key).or_default(),
                suggester.no_spaces.entry(no_spaces).or_default(),
            ] {
                if !forms.contains(&line) {
                    forms.push(line.clone());
                }
            }
        }
        data.multitoken = Some(suggester);
    }

    // confusion pairs: wrong;correct;POSTAG
    if paths.confusion_pairs_path.exists() {
        let text = fs::read_to_string(&paths.confusion_pairs_path).unwrap_or_default();
        let mut map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split(';').collect();
            if parts.len() != 3 {
                continue;
            }
            map.entry(parts[0].trim().to_lowercase())
                .or_default()
                .push((parts[1].trim().to_string(), parts[2].trim().to_string()));
        }
        data.confusion_pairs = Some(map);
    }

    // English contractions (ContractionSpellingRule, an older
    // AbstractSimpleReplaceRule without sub-rule ids, case-sensitive)
    let contractions_path = paths.speller_wordlist_path.with_file_name("contractions.txt");
    if lang_code.trim() == "en" && contractions_path.exists() {
        let text = fs::read_to_string(&contractions_path).unwrap_or_default();
        let mut table = crate::rule::filter_data::SimpleReplaceTable {
            prefix: "EN_CONTRACTION_SPELLING".to_string(),
            sub_ids: false,
            by_first_word: Default::default(),
        };
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim().to_string();
            if line.is_empty() || !line.contains('=') {
                continue;
            }
            let (wrong, correct) = line.split_once('=').unwrap();
            let wrong = wrong.trim();
            let corrects: Vec<String> = correct
                .split('|')
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            if wrong.is_empty() || corrects.is_empty() {
                continue;
            }
            table
                .by_first_word
                .entry(wrong.to_string())
                .or_default()
                .push((wrong.to_string(), corrects));
        }
        data.simple_replace = Some(vec![table]);
    }

    data
}

/// The XML reader trims the spaces at the edges of a pattern, which LanguageTool's SRX rules
/// rely on, so they are written as `\x20`.
fn adapt_srx(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;

    while let Some(start) = rest.find("break>").map(|i| i + "break>".len()) {
        out.push_str(&rest[..start]);
        let opening = out.ends_with("<beforebreak>") || out.ends_with("<afterbreak>");
        rest = &rest[start..];
        if !opening {
            continue;
        }

        let end = rest.find('<').unwrap_or_else(|| rest.len());
        let mut escaped = false;
        for (i, c) in rest[..end].char_indices() {
            if c == ' ' && (i == 0 || i + 1 == end) {
                out.push_str(if escaped { "x20" } else { "\\x20" });
            } else {
                out.push(c);
            }
            escaped = !escaped && c == '\\';
        }
        rest = &rest[end..];
    }

    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn adapt_srx_keeps_edge_spaces() {
        assert_eq!(
            super::adapt_srx(r"<beforebreak>(a|\()[(] </beforebreak><afterbreak> (b)</afterbreak>"),
            r"<beforebreak>(a|\()[(]\x20</beforebreak><afterbreak>\x20(b)</afterbreak>"
        );
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn an_existing_binary_is_replaced_only_by_a_complete_one() {
        let dir = std::env::temp_dir().join(format!("corylus-rename-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&a, "old a").unwrap();
        std::fs::write(&b, "old b").unwrap();
        let content = |p: &Path| std::fs::read_to_string(p).unwrap();

        let failed = write_then_rename([&a, &b], |first, _| {
            first.write_all(b"half")?;
            assert_eq!(content(&a), "old a");
            Err(Error::Unexpected("stop".into()))
        });
        assert!(failed.is_err());
        assert_eq!((content(&a), content(&b)), ("old a".into(), "old b".into()));

        write_then_rename([&a, &b], |first, second| {
            first.write_all(b"new a")?;
            second.write_all(b"new b")?;
            Ok(())
        })
        .unwrap();
        assert_eq!((content(&a), content(&b)), ("new a".into(), "new b".into()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
