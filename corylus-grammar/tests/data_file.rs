//! Reads the data files of storage/, whole and damaged.

use corylus_grammar::data_file::{open, DataError};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const STORAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");

/// A file that is deleted at the end of the test.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str, content: &[u8]) -> Temp {
        let path = std::env::temp_dir().join(format!("corylus-grammar-{}-{}", std::process::id(), name));
        std::fs::write(&path, content).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The first `length` bytes of a file of storage/, if it is built.
fn stored(name: &str, length: u64) -> Option<Vec<u8>> {
    let file = match std::fs::File::open(Path::new(STORAGE).join(name)) {
        Ok(file) => file,
        Err(_) => {
            eprintln!("SKIPPED: no storage/{}", name);
            return None;
        }
    };
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).unwrap();
    Some(bytes)
}

fn refusal(name: &str, content: &[u8]) -> String {
    let file = Temp::new(name, content);
    let result = open(&file.0);
    match result {
        Err(DataError::BadData(message)) => message,
        Err(DataError::NoData(error)) => panic!("{}: no_data {}", name, error),
        Ok(_) => panic!("{} was read", name),
    }
}

#[test]
fn a_file_with_a_wrong_header_is_refused() {
    let header = |format: &str, lang: &str, rules: &str| {
        format!(r#"{{"format":{},"language":"{}","rules":"{}","payloadBytes":1}}"#, format, lang, rules) + "\nx"
    };
    let mut long = format!(r#"{{"note":"{}"}}"#, "n".repeat(4085));
    long.push('\n');
    assert_eq!(long.len(), 4097);
    let version = "the rules version is not 1 to 64 characters";
    for (i, (content, message)) in [
        (String::new(), "no header line in the first 4096 bytes"),
        (long.clone(), "no header line in the first 4096 bytes"),
        // one byte less is read, and has no format
        (long.replacen('n', "", 1).replacen("ote", "nte", 1), "the header has no format number"),
        ("[1]\n".into(), "the header is not a JSON object"),
        ("\n".into(), "the header is not a JSON object"),
        (header("2", "es", "6.9"), "format 2 not supported; this engine reads format 1"),
        // the first check that fails is the one reported
        (header("2", "fr", ""), "format 2 not supported; this engine reads format 1"),
        (header("\"1\"", "es", "6.9"), "the header has no format number"),
        (header("1", "fr", "6.9"), "language fr not supported"),
        (header("1", "es", ""), version),
        (header("1", "es", &"9".repeat(65)), version),
        // the right length, but not the rules
        (header("1", "es", "6.9"), "data truncated or damaged"),
        (header("1", "es", "6.9") + "x", "data truncated or damaged"),
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(refusal(&format!("header-{}", i), content.as_bytes()), *message, "{}", i);
    }
}

#[test]
fn a_file_that_can_not_be_opened_is_no_data() {
    for path in [Path::new(STORAGE).join("none.cgd"), std::env::temp_dir()] {
        assert!(matches!(open(&path), Err(DataError::NoData(_))), "{}", path.display());
    }
}

#[test]
fn a_part_of_a_file_or_an_old_one_is_refused() {
    const DAMAGED: &str = "data truncated or damaged";
    if let Some(part) = stored("es.cgd", 10_000_000) {
        assert_eq!(refusal("part", &part), DAMAGED);

        // with the length corrected it is the decoding that fails
        let payload = 1 + part.iter().position(|byte| *byte == b'\n').unwrap();
        let header = |length| {
            format!(r#"{{"format":1,"language":"es","rules":"6.9","payloadBytes":{}}}"#, length) + "\n"
        };
        let mut content = header(part.len() - payload).into_bytes();
        content.extend_from_slice(&part[payload..]);
        assert_eq!(refusal("decoded-part", &content), DAMAGED);
    }
    if let Some(old) = stored("es_rules.bin", u64::MAX) {
        let message = refusal("old", &old);
        assert!(message.starts_with("no header line") || message.starts_with("the header is not"), "{}", message);
    }
}

#[test]
fn a_file_gives_the_alerts_of_its_parts() {
    for (lang, text) in [
        ("es", "Hay que esperar turno, dado a que en muchas ciudades la oferta es menor."),
        ("en", "She was not been here since Monday. So, the whistle blower left."),
    ] {
        // The separate parts are build intermediates, absent when the .cgd comes from a release.
        if ["{}.cgd", "{}_rules.bin", "{}_tokenizer.bin"]
            .iter()
            .any(|name| stored(&name.replace("{}", lang), 1).is_none())
        {
            continue;
        }
        let data = open(&Path::new(STORAGE).join(format!("{}.cgd", lang))).unwrap();
        assert_eq!(data.lang, lang);
        assert!(data.version.starts_with("6.9-"), "{}", data.version);
        let part = |name| format!("{}/{}_{}.bin", STORAGE, lang, name);
        let rules = corylus_grammar::Rules::with_lang(part("rules"), lang).unwrap();
        let tokenizer = corylus_grammar::Tokenizer::with_lang(part("tokenizer"), lang).unwrap();
        let found = data.rules.suggest(text, &data.tokenizer);
        assert!(!found.is_empty());
        assert_eq!(found, rules.suggest(text, &tokenizer));
    }
}
