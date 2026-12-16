//! Process-wide single-flight cache for shader compilation.

use std::hash::Hash;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

use crate::util_hash::HashMap;

type Slot<V> = Arc<OnceLock<Result<Arc<V>, String>>>;

/// Caches compiled artifacts per key across renderers in one process.
///
/// Concurrent callers for the same key wait on a single compilation. Failures
/// are evicted so a later call (or a waiter whose own `init` has not run yet)
/// retries.
pub struct OnceCache<K, V>(Mutex<Option<HashMap<K, Slot<V>>>>);

impl<K, V> Default for OnceCache<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> OnceCache<K, V> {
    #[must_use]
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// Whether `key` has already been initialized successfully.
    #[must_use]
    pub fn contains(&self, key: &K) -> bool
    where
        K: Eq + Hash,
    {
        self.0.lock().as_ref().and_then(|map| map.get(key)).and_then(|slot| slot.get()).is_some_and(Result::is_ok)
    }

    pub fn get_or_try_init(&self, key: &K, init: impl FnOnce() -> Result<V, String>) -> Result<Arc<V>, String>
    where
        K: Eq + Hash + Clone,
    {
        let mut init = Some(init);
        loop {
            let slot = {
                let mut map = self.0.lock();
                let map = map.get_or_insert_default();
                if let Some(slot) = map.get(key) {
                    Arc::clone(slot)
                } else {
                    let slot = Slot::default();
                    map.insert(key.clone(), Arc::clone(&slot));
                    slot
                }
            };
            let result = slot
                .get_or_init(|| match init.take() {
                    Some(init) => init().map(Arc::new),
                    None => Err("compiled before".to_owned()),
                })
                .clone();
            let Err(error) = result else { return result };
            let mut map = self.0.lock();
            if let Some(map) = map.as_mut()
                && map.get(key).is_some_and(|kept| Arc::ptr_eq(kept, &slot))
            {
                map.remove(key);
            }
            if init.is_none() {
                return Err(error);
            }
        }
    }
}
