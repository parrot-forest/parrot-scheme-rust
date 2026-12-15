//! Ordered string keys in bounded pages, shared by imports, lexical scopes and macro binding regions.
use crate::{Error, Result};
use alloc::{
    string::String,
    vec::{IntoIter, Vec},
};
type Entry<V> = (String, V);
pub(crate) type Entries<'a, V> = core::iter::Flatten<core::slice::Iter<'a, Vec<Entry<V>>>>;
// Bound how many bindings one insertion can move. Each page stays sorted,
// and the last key in one page is less than the first key in the next.
const PAGE_SIZE: usize = 32;

#[derive(Clone, Debug)]
pub(crate) struct NameTable<V> {
    pages: Vec<Vec<Entry<V>>>,
    len: usize,
}

impl<V> Default for NameTable<V> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            len: 0,
        }
    }
}

impl<V> NameTable<V> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn pop_last(&mut self) -> Option<Entry<V>> {
        let page = self.pages.last_mut()?;
        let entry = page.pop()?;
        if page.is_empty() {
            self.pages.pop();
        }
        self.len -= 1;
        Some(entry)
    }

    fn page(&self, key: &str) -> usize {
        self.pages
            .partition_point(|p| p.last().unwrap().0.as_str() < key)
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        let page = self.pages.get(self.page(key))?;
        let i = page.binary_search_by(|e| e.0.as_str().cmp(key)).ok()?;
        Some(&page[i].1)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        let idx = self.page(key);
        let page = self.pages.get_mut(idx)?;
        let i = page.binary_search_by(|e| e.0.as_str().cmp(key)).ok()?;
        Some(&mut page[i].1)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub(crate) fn try_set(
        &mut self,
        key: String,
        binding: V,
        diagnostic: &'static str,
    ) -> Result<Option<V>> {
        self.try_set_with_hint(key, binding, 0, diagnostic)
    }
    pub(crate) fn try_set_with_hint(
        &mut self,
        key: String,
        binding: V,
        expected: usize,
        diagnostic: &'static str,
    ) -> Result<Option<V>> {
        let storage_error = |_| Error::allocation_failed(diagnostic);
        if self
            .pages
            .last()
            .is_none_or(|last| last.last().unwrap().0 < key)
        {
            if let Some(page) = self.pages.last_mut().filter(|page| page.len() < PAGE_SIZE) {
                page.try_reserve(1).map_err(storage_error)?;
                page.push((key, binding));
            } else {
                let mut page = Vec::new();
                if self.pages.is_empty() && expected > 0 {
                    // Only reserve the first page and a bounded directory before the
                    // first insertion. An estimate never changes the set of keys.
                    page.try_reserve_exact(expected.min(PAGE_SIZE))
                        .map_err(storage_error)?;
                    self.pages
                        .try_reserve_exact(expected.div_ceil(PAGE_SIZE).min(4))
                        .map_err(storage_error)?;
                } else {
                    let capacity = if self.pages.is_empty() { 4 } else { PAGE_SIZE };
                    page.try_reserve_exact(capacity).map_err(storage_error)?;
                    self.pages.try_reserve(1).map_err(storage_error)?;
                }
                page.push((key, binding));
                self.pages.push(page);
            }
            self.len += 1;
            return Ok(None);
        }
        let mut index = self.page(&key);
        let mut slot = match self.pages[index].binary_search_by(|e| e.0.cmp(&key)) {
            Ok(i) => {
                return Ok(Some(core::mem::replace(
                    &mut self.pages[index][i].1,
                    binding,
                )));
            }
            Err(i) => i,
        };
        if self.pages[index].len() == PAGE_SIZE {
            // Reserve both containers before changing the published directory.
            let split = PAGE_SIZE / 2;
            let mut right = Vec::new();
            right
                .try_reserve(PAGE_SIZE - split + 1)
                .map_err(storage_error)?;
            self.pages.try_reserve(1).map_err(storage_error)?;
            right.extend(self.pages[index].drain(split..));
            self.pages.insert(index + 1, right);
            if slot >= split {
                index += 1;
                slot -= split;
            }
        } else {
            self.pages[index].try_reserve(1).map_err(storage_error)?;
        }
        self.pages[index].insert(slot, (key, binding));
        self.len += 1;
        Ok(None)
    }
    pub(crate) fn try_copy_with(
        &self,
        diagnostic: &'static str,
        mut copy: impl FnMut(&String, &V) -> Result<Entry<V>>,
    ) -> Result<Self> {
        let storage_error = |_| Error::allocation_failed(diagnostic);
        let mut pages = Vec::new();
        pages
            .try_reserve_exact(self.pages.len())
            .map_err(storage_error)?;
        for original in &self.pages {
            let mut page = Vec::new();
            page.try_reserve_exact(original.len())
                .map_err(storage_error)?;
            for (name, binding) in original {
                page.push(copy(name, binding)?);
            }
            pages.push(page);
        }
        Ok(Self {
            pages,
            len: self.len,
        })
    }
    pub(crate) fn entries(&self) -> Entries<'_, V> {
        self.pages.iter().flatten()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        self.entries().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.pages.iter_mut().flatten().map(|(_, v)| v)
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&String, &V) -> bool) {
        for page in &mut self.pages {
            let before = page.len();
            page.retain(|(name, binding)| keep(name, binding));
            self.len -= before - page.len();
        }
        self.pages.retain(|p| !p.is_empty());
    }
    #[cfg(test)]
    pub(crate) fn assert_valid_pages(&self) {
        assert!(
            self.pages
                .iter()
                .all(|page| !page.is_empty() && page.len() <= PAGE_SIZE)
        );
        assert_eq!(self.pages.iter().map(Vec::len).sum::<usize>(), self.len);
    }
}
/// 逐项释放空闲的名称表。退役字节码按批次释放时需要预先知道剩余条数，
/// 因此这里单独记下总长度并提供 `ExactSizeIterator`。
pub(crate) struct IntoEntries<V> {
    pages: IntoIter<Vec<Entry<V>>>,
    current: IntoIter<Entry<V>>,
    remaining: usize,
}
impl<V> Iterator for IntoEntries<V> {
    type Item = Entry<V>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(item) = self.current.next() {
                self.remaining -= 1;
                return Some(item);
            }
            let page = self.pages.next()?.into_iter();
            self.current = page;
        }
    }
}
impl<V> ExactSizeIterator for IntoEntries<V> {
    fn len(&self) -> usize {
        self.remaining
    }
}
impl<V> IntoIterator for NameTable<V> {
    type Item = Entry<V>;
    type IntoIter = IntoEntries<V>;
    fn into_iter(self) -> Self::IntoIter {
        IntoEntries {
            pages: self.pages.into_iter(),
            current: Vec::new().into_iter(),
            remaining: self.len,
        }
    }
}
#[cfg(test)]
impl<V> FromIterator<Entry<V>> for NameTable<V> {
    fn from_iter<I: IntoIterator<Item = Entry<V>>>(iter: I) -> Self {
        let mut out = Self::new();
        for (key, binding) in iter {
            out.try_set(key, binding, "Cannot construct test name table")
                .unwrap();
        }
        out
    }
}
#[cfg(test)]
impl<V, const N: usize> From<[Entry<V>; N]> for NameTable<V> {
    fn from(entries: [Entry<V>; N]) -> Self {
        entries.into_iter().collect()
    }
}
