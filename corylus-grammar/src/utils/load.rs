//! State shared by everything deserialized in one load of a binary. A serde visitor
//! gets no argument of its own, so it lives in a thread-local while the load runs.

use crate::Error;
use bincode::Options;
use fs_err::File;
use memmap2::Mmap;
use serde::de::DeserializeOwned;
use std::{
    any::{Any, TypeId},
    cell::RefCell,
    collections::{hash_map::Entry, HashMap},
    hash::Hash,
    io::{BufReader, Read},
    ops::Range,
    path::Path,
    sync::Arc,
};

#[derive(Default)]
struct Context {
    /// The file being read, if it is mapped.
    map: Option<Arc<Mmap>>,
    /// The equal pieces seen so far, one `HashMap<K, Arc<V>>` per kind.
    pools: HashMap<TypeId, Box<dyn Any>>,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = RefCell::new(None);
}

/// Puts the outer load back when this one ends, also on error or panic.
struct Guard(Option<Context>);

impl Drop for Guard {
    fn drop(&mut self) {
        let outer = self.0.take();
        CONTEXT.with(|context| *context.borrow_mut() = outer);
    }
}

fn enter(map: Option<Arc<Mmap>>) -> Guard {
    let new = Context {
        map,
        ..Context::default()
    };
    Guard(CONTEXT.with(|context| context.borrow_mut().replace(new)))
}

/// Deserializes a file from a memory map, so large byte fields stay in the file.
/// Such a file must be replaced by renaming: truncating it kills the process.
pub(crate) fn from_path<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let file = File::open(path)?;
    // a pipe can not be mapped
    if !file.metadata()?.is_file() {
        return from_reader(BufReader::new(file));
    }
    // Safety: the map is read-only; `compile` never writes into an existing binary
    let map = Arc::new(unsafe { Mmap::map(file.file())? });
    let _guard = enter(Some(map.clone()));
    Ok(bincode::deserialize(&map[..])?)
}

/// Deserializes the bytes of `map` from `start` to its end, like [from_path].
pub(crate) fn from_map<T: DeserializeOwned>(map: Arc<Mmap>, start: usize) -> Result<T, Error> {
    let _guard = enter(Some(map.clone()));
    // as `bincode::deserialize`, but bytes left at the end are an error
    let options = bincode::DefaultOptions::new().with_fixint_encoding();
    Ok(options.deserialize(&map[start..])?)
}

/// Deserializes from a stream; everything is owned.
pub(crate) fn from_reader<T: DeserializeOwned>(reader: impl Read) -> Result<T, Error> {
    let _guard = enter(None);
    Ok(bincode::deserialize_from(reader)?)
}

/// Gives equal pieces of a binary one allocation: within a load, the value made for
/// the first `key` is returned for the next ones. The tables are freed with the load.
pub(crate) fn shared<K, V>(key: K, make: impl FnOnce(&K) -> Arc<V>) -> Arc<V>
where
    K: Hash + Eq + 'static,
    V: ?Sized + 'static,
{
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let context = match context.as_mut() {
            Some(context) => context,
            None => return make(&key),
        };
        let pool = context
            .pools
            .entry(TypeId::of::<HashMap<K, Arc<V>>>())
            .or_insert_with(|| Box::new(HashMap::<K, Arc<V>>::new()))
            .downcast_mut::<HashMap<K, Arc<V>>>()
            .expect("the pool of this type");
        match pool.entry(key) {
            Entry::Occupied(entry) => entry.get().clone(),
            Entry::Vacant(entry) => {
                let value = make(entry.key());
                entry.insert(value).clone()
            }
        }
    })
}

/// Whether the current load reads from a mapped file.
pub(crate) fn is_mapped() -> bool {
    CONTEXT.with(|context| context.borrow().as_ref().map_or(false, |x| x.map.is_some()))
}

/// The current map and where `slice` lies in it, if it does.
pub(crate) fn range_in_map(slice: &[u8]) -> Option<(Arc<Mmap>, Range<usize>)> {
    CONTEXT.with(|context| {
        let map = context.borrow().as_ref()?.map.clone()?;
        let start = (slice.as_ptr() as usize).checked_sub(map.as_ptr() as usize)?;
        let end = start.checked_add(slice.len())?;
        (end <= map.len()).then(|| (map, start..end))
    })
}
