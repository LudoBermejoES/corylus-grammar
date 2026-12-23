//! A list of strings held in one buffer. For millions of short words a
//! `Vec<String>` spends more on headers and allocations than on the text.

use super::{bytes::Bytes, load};
use serde::{de::Error, de::SeqAccess, de::Visitor, Deserialize, Deserializer, Serialize, Serializer};
use std::{convert::TryInto, fmt, iter::FromIterator};

/// One string in this many has its position kept in a mapped list.
const STRIDE: usize = 16;
/// The length bincode writes before each string.
const PREFIX: usize = 8;

/// Serializes exactly like `Vec<String>`, so compiled binaries do not change.
#[derive(Debug, Clone)]
pub struct StringList(Repr);

#[derive(Debug, Clone)]
enum Repr {
    Owned {
        text: String,
        ends: Vec<u32>,
    },
    /// The strings as they are in the mapped file, each after its length.
    Mapped {
        bytes: Bytes,
        /// position of every [STRIDE]th string
        index: Vec<u32>,
        len: usize,
    },
}

impl Default for StringList {
    fn default() -> Self {
        StringList(Repr::Owned {
            text: String::new(),
            ends: Vec::new(),
        })
    }
}

/// The string whose length starts at `position`, and the position of the next one.
fn entry(bytes: &[u8], position: usize) -> (&[u8], usize) {
    let start = position + PREFIX;
    let length = bytes[position..start].try_into().expect("eight bytes");
    let end = start + u64::from_le_bytes(length) as usize;
    (&bytes[start..end], end)
}

impl StringList {
    /// Adds a string at the end.
    pub fn push(&mut self, string: &str) {
        if let Repr::Mapped { .. } = self.0 {
            *self = (0..self.len()).filter_map(|i| self.get(i)).collect();
        }
        if let Repr::Owned { text, ends } = &mut self.0 {
            text.push_str(string);
            assert!(text.len() <= u32::MAX as usize, "string list is full");
            ends.push(text.len() as u32);
        }
    }

    /// The string at `index`.
    pub fn get(&self, index: usize) -> Option<&str> {
        match &self.0 {
            Repr::Owned { text, ends } => {
                let end = *ends.get(index)? as usize;
                let start = match index {
                    0 => 0,
                    _ => ends[index - 1] as usize,
                };
                Some(&text[start..end])
            }
            Repr::Mapped { bytes, index: positions, len } => {
                if index >= *len {
                    return None;
                }
                let mut position = positions[index / STRIDE] as usize;
                for _ in 0..index % STRIDE {
                    position = entry(bytes, position).1;
                }
                let string = entry(bytes, position).0;
                Some(std::str::from_utf8(string).expect("checked when the list was read"))
            }
        }
    }

    /// Frees the spare room left by [StringList::push].
    pub fn shrink_to_fit(&mut self) {
        if let Repr::Owned { text, ends } = &mut self.0 {
            text.shrink_to_fit();
            ends.shrink_to_fit();
        }
    }

    /// Number of strings.
    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Owned { ends, .. } => ends.len(),
            Repr::Mapped { len, .. } => *len,
        }
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cfg(test)]
    fn is_mapped(&self) -> bool {
        matches!(self.0, Repr::Mapped { .. })
    }

    /// Reads a list whose strings the deserializer lends out of the mapped file.
    fn from_map<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Self, A::Error> {
        let misplaced = || A::Error::custom("strings are not where bincode writes them");
        let mut index = Vec::new();
        let mut len = 0;
        let mut region = None;

        while let Some(string) = seq.next_element::<&'de str>()? {
            let (map, range) = load::range_in_map(string.as_bytes()).ok_or_else(misplaced)?;
            let position = range.start.checked_sub(PREFIX).ok_or_else(misplaced)?;
            let (_, start, end) = region.get_or_insert((map, position, position));
            if position != *end {
                return Err(misplaced());
            }
            if len % STRIDE == 0 {
                index.push((position - *start).try_into().map_err(|_| misplaced())?);
            }
            *end = range.end;
            len += 1;
        }

        Ok(match region {
            Some((map, start, end)) => {
                index.shrink_to_fit();
                StringList(Repr::Mapped {
                    bytes: Bytes::mapped(map, start..end),
                    index,
                    len,
                })
            }
            None => StringList::default(),
        })
    }
}

impl<S: AsRef<str>> FromIterator<S> for StringList {
    fn from_iter<I: IntoIterator<Item = S>>(strings: I) -> Self {
        let mut list = StringList::default();
        for string in strings {
            list.push(string.as_ref());
        }
        list
    }
}

impl Serialize for StringList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // by index: bincode needs the length up front
        serializer.collect_seq((0..self.len()).map(|i| self.get(i).unwrap_or_default()))
    }
}

impl<'de> Deserialize<'de> for StringList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ListVisitor;

        impl<'de> Visitor<'de> for ListVisitor {
            type Value = StringList;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list of strings")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<StringList, A::Error> {
                if load::is_mapped() {
                    return StringList::from_map(seq);
                }
                let mut list = StringList::default();
                while let Some(string) = seq.next_element::<String>()? {
                    list.push(&string);
                }
                list.shrink_to_fit();
                Ok(list)
            }
        }

        deserializer.deserialize_seq(ListVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_the_same_bytes_as_a_vector() {
        let words = vec!["casa".to_string(), String::new(), "árbol".to_string()];
        let bytes = bincode::serialize(&words).unwrap();
        let list: StringList = bincode::deserialize(&bytes).unwrap();

        assert_eq!(list.len(), 3);
        assert_eq!(list.get(2), Some("árbol"));
        assert_eq!(list.get(1), Some(""));
        assert_eq!(list.get(3), None);
        assert_eq!(bincode::serialize(&list).unwrap(), bytes);
    }

    #[test]
    fn a_mapped_list_and_a_streamed_one_give_the_same_strings() {
        for n in [0usize, 1, 15, 16, 17, 32, 33, 100] {
            let words: Vec<String> = (0..n)
                .map(|i| match i % 3 {
                    0 => String::new(),
                    1 => format!("árbol {} ñ€", i),
                    _ => "x".repeat(i % 7 + 1),
                })
                .collect();
            // something before and after, as in a binary
            let bytes = bincode::serialize(&(7u8, &words, 9u32)).unwrap();
            let path = std::env::temp_dir().join(format!("corylus-list-{}-{}", std::process::id(), n));
            std::fs::write(&path, &bytes).unwrap();

            let mapped: (u8, StringList, u32) = load::from_path(&path).unwrap();
            let streamed: (u8, StringList, u32) = load::from_reader(&bytes[..]).unwrap();
            std::fs::remove_file(&path).unwrap();

            assert_eq!(mapped.1.is_mapped(), n > 0);
            assert!(!streamed.1.is_mapped());
            for list in [&mapped.1, &streamed.1] {
                assert_eq!(list.len(), n);
                let got: Vec<_> = (0..n).map(|i| list.get(i).unwrap()).collect();
                assert_eq!(got, words);
                assert_eq!(list.get(n), None);
            }
            assert_eq!(bincode::serialize(&mapped).unwrap(), bytes);
            assert_eq!(mapped.2, 9);

            let mut grown = mapped.1;
            grown.push("more");
            assert_eq!(grown.len(), n + 1);
            assert_eq!(grown.get(n), Some("more"));
            assert_eq!(grown.get(0), words.first().map(|x| x.as_str()).or(Some("more")));
        }
    }
}
