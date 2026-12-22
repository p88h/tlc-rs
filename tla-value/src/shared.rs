//! A list that several owners share. It becomes read-only when it is final.
//! Design: obsidian-vault/01-Architecture/ARCHITECTURE.md

use std::fmt;
use std::sync::{Arc, OnceLock, Weak};

use crate::spin::{lock, Spin};

type SealedCacheSlot<T> = Option<(Weak<SharedList<T>>, Arc<SharedList<T>>)>;

pub(crate) struct LocalSealedCache<T> {
    slots: [SealedCacheSlot<T>; 16],
}

impl<T> LocalSealedCache<T> {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [const { None }; 16],
        }
    }

    #[inline]
    pub(crate) fn get(&self, source: &Arc<SharedList<T>>) -> Option<Arc<SharedList<T>>> {
        let ptr = Arc::as_ptr(source);
        let addr = ptr as usize;
        let idx = ((addr >> 4) ^ (addr >> 12)) & 15;
        if let Some((weak, local)) = &self.slots[idx] {
            if Weak::as_ptr(weak) == ptr && Arc::strong_count(local) <= 256 {
                return Some(Arc::clone(local));
            }
        }
        None
    }

    #[inline]
    pub(crate) fn insert(&mut self, source: &Arc<SharedList<T>>, local: Arc<SharedList<T>>) {
        let addr = Arc::as_ptr(source) as usize;
        let idx = ((addr >> 4) ^ (addr >> 12)) & 15;
        self.slots[idx] = Some((Arc::downgrade(source), local));
    }

    #[inline]
    pub(crate) fn get_or_insert(
        &mut self,
        source: &Arc<SharedList<T>>,
        clone_items: impl FnOnce(&[T]) -> Vec<T>,
    ) -> Option<Arc<SharedList<T>>> {
        let items = source.frozen()?;
        if let Some(local) = self.get(source) {
            return Some(local);
        }
        let local = Arc::new(SharedList::sealed(clone_items(items)));
        self.insert(source, Arc::clone(&local));
        Some(local)
    }
}

/// The domain of a function or the names of a record.
/// While it is open, a read takes the lock. After `seal`, a read takes no lock.
pub struct SharedList<T> {
    live: Spin<Box<[T]>>,
    frozen: OnceLock<Box<[T]>>,
}

impl<T> SharedList<T> {
    /// A list that can change in place (its owner is not normalized).
    pub fn open(items: Vec<T>) -> SharedList<T> {
        SharedList {
            live: Spin::new(items.into_boxed_slice()),
            frozen: OnceLock::new(),
        }
    }

    /// A list that is final from the start (its owner is normalized).
    pub fn sealed(items: Vec<T>) -> SharedList<T> {
        SharedList {
            live: Spin::new(Box::default()),
            frozen: OnceLock::from(items.into_boxed_slice()),
        }
    }

    pub fn is_sealed(&self) -> bool {
        self.frozen.get().is_some()
    }

    /// The items of a sealed list. `None` while the list is open.
    pub(crate) fn frozen(&self) -> Option<&[T]> {
        self.frozen.get().map(|items| &items[..])
    }

    /// Runs `read` on the items. A sealed list takes no lock.
    /// An open list keeps its lock while `read` runs.
    pub fn with<R>(&self, read: impl FnOnce(&[T]) -> R) -> R {
        if let Some(items) = self.frozen.get() {
            return read(items);
        }
        let live = lock(&self.live);
        match self.frozen.get() {
            Some(items) => {
                drop(live);
                read(items)
            }
            None => read(&live),
        }
    }

    /// Runs `read` on one item, as `with` does.
    pub fn with_at<R>(&self, index: usize, read: impl FnOnce(&T) -> R) -> R {
        self.with(|items| read(&items[index]))
    }

    pub fn len(&self) -> usize {
        self.with(|items| items.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A copy of one item. The lock, if any, is free again when this returns.
    pub fn item(&self, index: usize) -> T
    where
        T: Clone,
    {
        self.with_at(index, T::clone)
    }

    /// A copy of all items.
    pub fn to_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.with(<[T]>::to_vec)
    }

    /// Changes the items in place. `None` when the list is sealed (it is final).
    pub fn edit<R>(&self, change: impl FnOnce(&mut [T]) -> R) -> Option<R> {
        if self.frozen.get().is_some() {
            return None;
        }
        let mut live = lock(&self.live);
        if self.frozen.get().is_some() {
            return None;
        }
        Some(change(&mut live))
    }

    /// `items.swap(a, b)`. `false` when the list is sealed.
    pub fn swap(&self, a: usize, b: usize) -> bool {
        self.edit(|items| items.swap(a, b)).is_some()
    }

    /// `items[index] = item`. `false` when the list is sealed.
    pub fn put(&self, index: usize, item: T) -> bool {
        self.edit(|items| items[index] = item).is_some()
    }

    /// Makes the list final. The items move to the frozen cell. No item is copied.
    pub fn seal(&self) {
        if self.frozen.get().is_some() {
            return;
        }
        let mut live = lock(&self.live);
        if self.frozen.get().is_some() {
            return;
        }
        let items = std::mem::take(&mut *live);
        if self.frozen.set(items).is_err() {
            unreachable!("a list is sealed only while its own lock is held");
        }
    }

    /// The lock of the open list. Tests hold it to prove that a sealed read does not take it.
    #[cfg(test)]
    pub(crate) fn hold_live(&self) -> impl Sized + '_ {
        lock(&self.live)
    }
}

impl<T: fmt::Debug> fmt::Debug for SharedList<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with(|items| items.fmt(out))
    }
}

#[cfg(test)]
mod tests {
    use super::SharedList;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn an_open_list_changes_in_place_until_it_is_sealed() {
        let list = SharedList::open(vec![3, 1, 2]);
        assert!(!list.is_sealed());
        assert!(list.swap(0, 1));
        assert!(list.put(2, 9));
        assert_eq!(list.to_vec(), [1, 3, 9]);
        list.seal();
        assert!(list.is_sealed());
        assert_eq!(list.to_vec(), [1, 3, 9]);
        assert!(!list.swap(0, 1));
        assert!(!list.put(0, 5));
        assert!(list.edit(|items| items.len()).is_none());
        assert_eq!(list.len(), 3);
        assert_eq!(list.frozen(), Some(&[1, 3, 9][..]));
        list.seal();
        assert_eq!(list.item(2), 9);
    }

    #[test]
    fn a_sealed_list_starts_final_and_an_empty_list_is_empty() {
        let list = SharedList::sealed(vec![4, 5]);
        assert!(list.is_sealed());
        assert_eq!(list.with_at(1, |item| *item), 5);
        assert!(SharedList::<u8>::open(Vec::new()).is_empty());
        assert_eq!(format!("{list:?}"), "[4, 5]");
    }

    #[test]
    fn a_sealed_list_is_read_while_its_open_lock_is_held() {
        let list = std::sync::Arc::new(SharedList::open(vec![1, 2, 3]));
        list.seal();
        let held = list.hold_live();
        let reader = std::sync::Arc::clone(&list);
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send((reader.len(), reader.item(1)));
        });
        let answer = receiver.recv_timeout(Duration::from_secs(2)).ok();
        drop(held);
        assert_eq!(answer, Some((3, 2)), "a sealed read waited for the lock");
    }

    #[test]
    fn a_reader_never_sees_the_empty_live_vec_while_the_list_is_sealed() {
        for _ in 0..200 {
            let list = SharedList::open(vec![7u32, 8, 9]);
            std::thread::scope(|scope| {
                for _ in 0..3 {
                    scope.spawn(|| {
                        for _ in 0..2000 {
                            let seen = list.with(|items| (items.len(), items[0]));
                            assert_eq!(seen, (3, 7));
                        }
                    });
                }
                scope.spawn(|| list.seal());
            });
            assert!(list.is_sealed());
        }
    }

    /// CD-TLARS-104: the peak memory limit is +2%. Each list is 16 bytes over the old `Spin<Vec>`.
    #[test]
    fn a_shared_list_costs_48_bytes_of_inline_size() {
        assert_eq!(std::mem::size_of::<SharedList<u32>>(), 48);
        assert_eq!(std::mem::size_of::<SharedList<tla_intern::Tok>>(), 48);
    }

    #[test]
    fn local_sealed_cache_never_reuses_dropped_source_across_allocations() {
        let mut cache = super::LocalSealedCache::<u32>::new();
        for round in 0..512u32 {
            let source = std::sync::Arc::new(SharedList::sealed(vec![round, round + 1]));
            let first = cache.get_or_insert(&source, <[u32]>::to_vec).unwrap();
            let second = cache.get_or_insert(&source, <[u32]>::to_vec).unwrap();
            assert!(std::sync::Arc::ptr_eq(&first, &second));
            assert_eq!(first.to_vec(), vec![round, round + 1]);
            drop(source);

            let distinct = std::sync::Arc::new(SharedList::sealed(vec![
                round + 100,
                round + 200,
                round + 300,
            ]));
            let out = cache.get_or_insert(&distinct, <[u32]>::to_vec).unwrap();
            assert_eq!(out.to_vec(), vec![round + 100, round + 200, round + 300]);
        }
    }
}
