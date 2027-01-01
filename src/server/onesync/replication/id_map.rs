use std::{
    iter::{Copied, Zip},
    ops::Index,
    slice,
};

const SPARE: usize = 64;

pub(super) struct IdMap<V> {
    ids: Vec<u16>,
    values: Vec<V>,
}

pub(super) struct Cursor<'a, V> {
    ids: &'a [u16],
    values: slice::IterMut<'a, V>,
}

impl<'a, V> Cursor<'a, V> {
    pub(super) fn seek(&mut self, id: u16) -> Option<&'a mut V> {
        let skipped = self.ids.iter().take_while(|&&known| known < id).count();
        let found = self.ids.get(skipped) == Some(&id);
        let passed = skipped + usize::from(found);
        self.ids = &self.ids[passed..];
        let last = self.values.nth(passed.checked_sub(1)?);
        last.filter(|_| found)
    }
}

impl<V> Default for IdMap<V> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            values: Vec::new(),
        }
    }
}

impl<V> IdMap<V> {
    pub(super) fn len(&self) -> usize {
        self.ids.len()
    }

    pub(super) fn contains_key(&self, id: &u16) -> bool {
        self.ids.binary_search(id).is_ok()
    }

    pub(super) fn get(&self, id: &u16) -> Option<&V> {
        let index = self.ids.binary_search(id).ok()?;
        Some(&self.values[index])
    }

    pub(super) fn get_mut(&mut self, id: &u16) -> Option<&mut V> {
        let index = self.ids.binary_search(id).ok()?;
        Some(&mut self.values[index])
    }

    pub(super) fn get_or_insert_with(
        &mut self,
        id: u16,
        value: impl FnOnce() -> V,
    ) -> (&mut V, bool) {
        let (index, added) = match self.ids.binary_search(&id) {
            Ok(index) => (index, false),
            Err(index) => {
                if self.ids.len() == self.ids.capacity() {
                    let spare = (self.len() / 4).max(8);
                    self.ids.reserve_exact(spare);
                    self.values.reserve_exact(spare);
                }
                self.ids.insert(index, id);
                self.values.insert(index, value());
                (index, true)
            }
        };
        (&mut self.values[index], added)
    }

    pub(super) fn remove(&mut self, id: &u16) -> Option<V> {
        let index = self.ids.binary_search(id).ok()?;
        self.ids.remove(index);
        let value = self.values.remove(index);
        self.release_spare();
        Some(value)
    }

    pub(super) fn remove_sorted(&mut self, ids: &[u16]) {
        if ids.is_empty() {
            return;
        }
        let mut known = self.ids.iter();
        self.values.retain(|_| {
            known
                .next()
                .is_some_and(|id| ids.binary_search(id).is_err())
        });
        self.ids.retain(|id| ids.binary_search(id).is_err());
        self.release_spare();
    }

    fn release_spare(&mut self) {
        if self.ids.capacity() > SPARE.max(self.len() * 4) {
            self.ids.shrink_to(self.len() * 5 / 4);
            self.values.shrink_to(self.len() * 5 / 4);
        }
    }

    pub(super) fn keys(&self) -> slice::Iter<'_, u16> {
        self.ids.iter()
    }

    pub(super) fn values_mut(&mut self) -> slice::IterMut<'_, V> {
        self.values.iter_mut()
    }

    pub(super) fn cursor(&mut self) -> Cursor<'_, V> {
        Cursor {
            ids: &self.ids,
            values: self.values.iter_mut(),
        }
    }

    pub(super) fn iter(&self) -> Zip<Copied<slice::Iter<'_, u16>>, slice::Iter<'_, V>> {
        self.ids.iter().copied().zip(&self.values)
    }

    pub(super) fn iter_mut(&mut self) -> Zip<Copied<slice::Iter<'_, u16>>, slice::IterMut<'_, V>> {
        self.ids.iter().copied().zip(&mut self.values)
    }
}

#[cfg(test)]
impl<V> IdMap<V> {
    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn insert(&mut self, id: u16, value: V) {
        self.remove(&id);
        self.get_or_insert_with(id, || value);
    }
}

impl<V> Index<&u16> for IdMap<V> {
    type Output = V;

    fn index(&self, id: &u16) -> &V {
        self.get(id).expect("known object ID")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn keeps_the_values_with_their_ids_and_gives_memory_back() {
        let mut map = IdMap::default();
        let mut expected = BTreeMap::new();
        for step in 0..2000_u16 {
            let id = step.wrapping_mul(40_503) % 3000;
            let (value, added) = map.get_or_insert_with(id, || step);
            assert_eq!(added, !expected.contains_key(&id));
            assert_eq!(*value, *expected.entry(id).or_insert(step));
        }
        assert!(
            map.iter()
                .eq(expected.iter().map(|(&id, value)| (id, value)))
        );
        let mut cursor = map.cursor();
        for id in (0..3000).filter(|id| id % 7 != 3) {
            assert_eq!(cursor.seek(id).copied(), expected.get(&id).copied());
        }
        let gone: Vec<_> = (0..3000).filter(|id| id % 100 != 7).collect();
        map.remove_sorted(&gone);
        expected.retain(|id, _| id % 100 == 7);
        assert!(
            map.iter()
                .eq(expected.iter().map(|(&id, value)| (id, value)))
        );
        for id in gone {
            assert_eq!(map.remove(&id), None);
        }
        for (id, value) in expected {
            assert_eq!(map[&id], value);
            assert_eq!(map.remove(&id), Some(value));
        }
        assert!(map.ids.capacity() <= SPARE && map.values.capacity() <= SPARE);
    }
}
