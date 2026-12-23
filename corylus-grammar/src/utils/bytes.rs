//! Bytes of a binary that can stay in its mapped file instead of on the heap.

use super::load;
use memmap2::Mmap;
use serde::{de::Visitor, Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, ops::Deref, ops::Range, sync::Arc};

/// Serializes exactly like `Vec<u8>`, so compiled binaries do not change.
#[derive(Clone)]
pub struct Bytes(Inner);

#[derive(Clone)]
enum Inner {
    Owned(Vec<u8>),
    /// Mapped pages are clean file cache, which the system can drop.
    Mapped(Arc<Mmap>, Range<usize>),
}

impl Bytes {
    /// `range` must lie inside `map`.
    pub(crate) fn mapped(map: Arc<Mmap>, range: Range<usize>) -> Self {
        Bytes(Inner::Mapped(map, range))
    }

    /// Whether the content is in a mapped file.
    #[cfg(test)]
    pub(crate) fn is_mapped(&self) -> bool {
        matches!(self.0, Inner::Mapped(..))
    }
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            Inner::Owned(bytes) => bytes,
            Inner::Mapped(map, range) => &map[range.clone()],
        }
    }
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        Bytes(Inner::Owned(bytes))
    }
}

impl Default for Bytes {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Bytes({} bytes)", self.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BytesVisitor;

        impl<'de> Visitor<'de> for BytesVisitor {
            type Value = Bytes;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("bytes")
            }

            fn visit_borrowed_bytes<E>(self, bytes: &'de [u8]) -> Result<Bytes, E> {
                Ok(match load::range_in_map(bytes) {
                    Some((map, range)) => Bytes(Inner::Mapped(map, range)),
                    None => bytes.to_vec().into(),
                })
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Bytes, E> {
                Ok(bytes.to_vec().into())
            }

            fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Bytes, E> {
                Ok(bytes.into())
            }
        }

        if load::is_mapped() {
            deserializer.deserialize_bytes(BytesVisitor)
        } else {
            // takes over the buffer the reader filled, without a second copy
            deserializer.deserialize_byte_buf(BytesVisitor)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_the_same_bytes_as_a_vector() {
        for content in [vec![], vec![0u8, 1, 255, 128]] {
            let written = bincode::serialize(&content).unwrap();
            let bytes: Bytes = bincode::deserialize(&written).unwrap();
            assert_eq!(&bytes[..], &content[..]);
            assert_eq!(bincode::serialize(&bytes).unwrap(), written);
        }
    }

    #[test]
    fn a_mapped_file_keeps_a_range_and_a_stream_owns_the_bytes() {
        let content: Vec<u8> = (0..200).collect();
        let written = bincode::serialize(&(7u32, &content, &content)).unwrap();
        let path = std::env::temp_dir().join(format!("corylus-bytes-{}", std::process::id()));
        std::fs::write(&path, &written).unwrap();

        let mapped: (u32, Bytes, Bytes) = load::from_path(&path).unwrap();
        let streamed: (u32, Bytes, Bytes) = load::from_reader(&written[..]).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert!(mapped.1.is_mapped() && mapped.2.is_mapped());
        assert!(!streamed.1.is_mapped() && !streamed.2.is_mapped());
        assert_eq!(&mapped.1[..], &content[..]);
        assert_eq!(&mapped.2[..], &streamed.2[..]);
        assert_eq!(bincode::serialize(&mapped).unwrap(), written);
        // no load is left open
        assert!(!load::is_mapped());
    }
}
