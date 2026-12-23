//! The data file of a language, `<lang>.cgd`: a header line and then the rules and the tokenizer.
//! The layout is in openspec/changes/first-engine/design.md, "Data file".

use crate::{utils::load, Rules, Tokenizer};
use memmap2::Mmap;
use serde_json::Value;
use std::{fs::File, path::Path, sync::Arc};
use thiserror::Error;

/// The data format this version reads.
pub const FORMAT: u64 = 1;
/// Longest header line, with its line feed.
const MAX_HEADER: usize = 4096;

/// The content of a data file.
pub struct DataFile {
    /// `es` or `en`.
    pub lang: String,
    /// Version and date of the LanguageTool snapshot the rules come from.
    pub version: String,
    #[allow(missing_docs)]
    pub rules: Rules,
    #[allow(missing_docs)]
    pub tokenizer: Tokenizer,
}

/// Why a data file can not be used.
#[derive(Debug, Error)]
pub enum DataError {
    /// It can not be opened.
    #[error("cannot open the data file: {0}")]
    NoData(#[from] std::io::Error),
    /// It fails a check.
    #[error("{0}")]
    BadData(String),
}

fn bad(message: impl Into<String>) -> DataError {
    DataError::BadData(message.into())
}

/// Reads a data file, ready to check. It stays mapped while the rules and the tokenizer live:
/// replace it by renaming a new one over it, never in place.
pub fn open(path: &Path) -> Result<DataFile, DataError> {
    // Safety: the map is read-only; the build and Corylus never write into an existing file
    let map = Arc::new(unsafe { Mmap::map(&File::open(path)?)? });

    let start = map.iter().take(MAX_HEADER).position(|byte| *byte == b'\n');
    let start = 1 + start.ok_or_else(|| bad("no header line in the first 4096 bytes"))?;
    let header = match serde_json::from_slice(&map[..start]) {
        Ok(Value::Object(header)) => header,
        _ => return Err(bad("the header is not a JSON object")),
    };
    match header.get("format").and_then(Value::as_u64) {
        Some(FORMAT) => {}
        Some(other) => {
            let message = format!("format {} not supported; this engine reads format {}", other, FORMAT);
            return Err(bad(message));
        }
        None => return Err(bad("the header has no format number")),
    }
    let lang = match header.get("language").and_then(Value::as_str) {
        Some(lang @ ("es" | "en")) => lang.to_string(),
        Some(other) => return Err(bad(format!("language {} not supported", other))),
        None => return Err(bad("the header has no language")),
    };
    let version = match header.get("rules").and_then(Value::as_str) {
        Some(version) if (1..=64).contains(&version.chars().count()) => version.to_string(),
        _ => return Err(bad("the rules version is not 1 to 64 characters")),
    };
    let damaged = || bad("data truncated or damaged");
    if header.get("payloadBytes").and_then(Value::as_u64) != Some((map.len() - start) as u64) {
        return Err(damaged());
    }

    // the dictionaries panic on some damaged bytes, and nothing of them outlives the panic
    let decode = std::panic::AssertUnwindSafe(|| {
        load::from_map::<(String, Rules, Tokenizer)>(map, start).map(|(options, mut rules, mut tokenizer)| {
            rules.set_lang(&lang, &options);
            rules.discard_examples();
            tokenizer.set_lang(&lang);
            (rules, tokenizer)
        })
    });
    match std::panic::catch_unwind(decode) {
        Ok(Ok((rules, tokenizer))) => Ok(DataFile { lang, version, rules, tokenizer }),
        _ => Err(damaged()),
    }
}
