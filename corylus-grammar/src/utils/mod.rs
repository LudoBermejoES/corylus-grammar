use lazy_static::lazy_static;

pub(crate) mod strings;
pub mod bytes;
pub(crate) mod clock;
pub mod load;
pub mod parallelism;
pub mod regex;

use regex::Regex;

/// Serializes a hash map like serde does, but sorted: a hash map iterates in a random order,
/// and two builds must write the same bytes.
pub(crate) fn in_key_order<K, V, S>(
    map: &std::collections::HashMap<K, V>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    K: serde::Serialize + Ord,
    V: serde::Serialize,
    S: serde::Serializer,
{
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// see https://stackoverflow.com/questions/38406793/why-is-capitalizing-the-first-letter-of-a-string-so-convoluted-in-rust
pub fn apply_to_first<F>(string: &str, func: F) -> String
where
    F: Fn(char) -> String,
{
    let mut c = string.chars();
    match c.next() {
        None => String::new(),
        Some(first) => func(first) + c.as_str(),
    }
}

pub fn is_title_case(string: &str) -> bool {
    let mut char_case = string.chars().map(|x| x.is_uppercase());

    char_case.next().unwrap_or(false) && !char_case.any(|x| x)
}

pub fn is_uppercase(string: &str) -> bool {
    !string.chars().any(|x| x.is_lowercase())
}

/// Uppercases the first letter or digit, also after an opening quote (LT's `uppercaseFirstChar`).
pub fn uppercase_first_letter(string: &str) -> String {
    match string.find(char::is_alphanumeric) {
        Some(i) => {
            string[..i].to_string()
                + &apply_to_first(&string[i..], |c| c.to_uppercase().collect())
        }
        None => string.to_string(),
    }
}

// remove duplicate whitespaces
pub fn normalize_whitespace(string: &str) -> String {
    lazy_static! {
        static ref REGEX: Regex = Regex::new(r"(\s)\s+".into());
    }

    REGEX.replace_all(string, "$1")
}

#[inline]
pub fn splitting_chars() -> &'static str {
    r##"¡¿«»'’`´‘],.:;!?/\()<=>„“”"+#…*[{"##
}

#[inline]
pub fn no_space_chars() -> &'static str {
    r##","##
}

pub fn fix_nospace_chars(text: &str) -> String {
    text.char_indices()
        .filter(|(i, c)| {
            if c.is_whitespace() {
                !no_space_chars()
                    .chars()
                    .any(|nospace_c| text[(i + c.len_utf8())..].starts_with(nospace_c))
            } else {
                true
            }
        })
        .map(|x| x.1)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    #[test]
    fn hash_maps_are_written_in_key_order() {
        #[derive(serde::Serialize)]
        struct Unordered(#[serde(serialize_with = "super::in_key_order")] HashMap<u32, String>);

        let entries = || (0..200u32).map(|i| (i, i.to_string()));
        let sorted = bincode::serialize(&entries().collect::<BTreeMap<_, _>>()).unwrap();
        assert_eq!(bincode::serialize(&Unordered(entries().collect())).unwrap(), sorted);
    }
}
