//! UID lookup can yield with a byte offset into either level of the sorted index.
use crate::heap::SymbolName;
use crate::{Error, ErrorKind, Result, heap::Value};
use alloc::vec::Vec;
use core::cmp::Ordering;

const PAGE: usize = 64;
const LIMIT: usize = 4096;
type Entry = (SymbolName, Value);
pub(crate) type Entries<'a> = core::iter::Flatten<core::slice::Iter<'a, Vec<Entry>>>;

#[derive(Default)]
pub(crate) struct Registry {
    pages: Vec<Vec<Entry>>,
    len: usize,
}

pub(super) enum Position {
    Found(Value),
    Vacant(usize, usize),
}

pub(super) struct Reservation {
    page: usize,
    index: usize,
    growth: Growth,
}
enum Growth {
    InPlace,
    Edge(Vec<Entry>),
    Split(Vec<Entry>, Vec<Entry>),
}

impl Registry {
    pub(crate) fn iter(&self) -> Entries<'_> {
        self.pages.iter().flatten()
    }

    pub(super) fn reserve(&mut self, page: usize, index: usize) -> Result<Reservation> {
        if self.len() >= LIMIT {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Record UID registry limit exceeded",
            ));
        }
        let failed = |_| Error::allocation_failed("Record UID registry allocation failed");
        if let Some(entries) = self.pages.get_mut(page) {
            if entries.len() < PAGE {
                if entries.len() == entries.capacity() {
                    entries
                        .try_reserve_exact(8.min(PAGE - entries.len()))
                        .map_err(failed)?;
                }
                return Ok(Reservation {
                    page,
                    index,
                    growth: Growth::InPlace,
                });
            }
        }
        self.pages.try_reserve(1).map_err(failed)?;
        let allocate = |capacity| -> Result<Vec<Entry>> {
            let mut v = Vec::new();
            v.try_reserve_exact(capacity).map_err(failed)?;
            Ok(v)
        };
        if (page == 0 && index == 0) || (index == PAGE && page + 1 == self.pages.len()) {
            return Ok(Reservation {
                page: page + usize::from(index == PAGE),
                index: 0,
                growth: Growth::Edge(allocate(4)?),
            });
        }
        let left = allocate(PAGE / 2 + usize::from(index < PAGE / 2))?;
        let right = allocate(PAGE / 2 + usize::from(index >= PAGE / 2))?;
        Ok(Reservation {
            page,
            index,
            growth: Growth::Split(left, right),
        })
    }

    // Reserve all owners up front. Never grow a page after publishing to the heap.
    pub(super) fn commit(&mut self, slot: Reservation, item: Entry) {
        let Reservation {
            mut page,
            mut index,
            growth,
        } = slot;
        match growth {
            Growth::InPlace => {}
            Growth::Edge(new) => self.pages.insert(page, new),
            Growth::Split(mut left, mut right) => {
                let mut old = self.pages[page].drain(..);
                left.extend(old.by_ref().take(PAGE / 2));
                right.extend(old);
                self.pages[page] = left;
                self.pages.insert(page + 1, right);
                if index >= PAGE / 2 {
                    page += 1;
                    index -= PAGE / 2;
                }
            }
        }
        self.pages[page].insert(index, item);
        self.len += 1;
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }
    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
    #[cfg(test)]
    pub(crate) fn first_mut(&mut self) -> &mut Entry {
        &mut self.pages[0][0]
    }
    #[cfg(test)]
    pub(crate) fn push(&mut self, entry: Entry) {
        let p = self.pages.len().saturating_sub(1);
        let i = self.pages.last().map_or(0, Vec::len);
        let slot = self.reserve(p, i).unwrap();
        self.commit(slot, entry);
    }
}

#[cfg(test)]
impl From<Vec<Entry>> for Registry {
    fn from(entries: Vec<Entry>) -> Self {
        let mut result = Self::default();
        for item in entries {
            result.push(item);
        }
        result
    }
}

pub(crate) struct Search {
    len: usize,
    page: Option<usize>,
    lo: usize,
    hi: usize,
    offset: usize,
}

impl Search {
    pub(super) fn new(table: &Registry) -> Self {
        Self {
            len: table.len,
            page: None,
            lo: 0,
            hi: table.pages.len(),
            offset: 0,
        }
    }

    pub(super) fn advance(&mut self, table: &Registry, uid: &SymbolName) -> Option<Position> {
        if self.len != table.len {
            *self = Self::new(table);
        }
        if table.pages.is_empty() {
            return Some(Position::Vacant(0, 0));
        }
        let mut remaining = super::NAME_BYTES_PER_SLICE;
        loop {
            if self.lo == self.hi {
                if let Some(page) = self.page {
                    return Some(Position::Vacant(page, self.lo));
                }
                if self.lo == table.pages.len() {
                    let last = self.lo - 1;
                    return Some(Position::Vacant(last, table.pages[last].len()));
                }
                self.page = Some(self.lo);
                self.hi = table.pages[self.lo].len();
                self.lo = 0;
            }
            let mid = (self.lo + self.hi) / 2;
            let (key, value) = match self.page {
                Some(page) => &table.pages[page][mid],
                None => table.pages[mid].last().unwrap(),
            };
            if SymbolName::ptr_eq(key, uid) {
                return Some(Position::Found(value.clone()));
            }
            let shared = key.len().min(uid.len());
            let end = shared.min(self.offset.saturating_add(remaining));
            let ordering = key.as_bytes()[self.offset..end].cmp(&uid.as_bytes()[self.offset..end]);
            remaining -= end - self.offset;
            if ordering == Ordering::Equal && end < shared {
                self.offset = end;
                return None;
            }
            self.offset = 0;
            match ordering.then_with(|| key.len().cmp(&uid.len())) {
                Ordering::Equal => return Some(Position::Found(value.clone())),
                Ordering::Less => self.lo = mid + 1,
                Ordering::Greater => self.hi = mid,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec};
    #[test]
    fn record_uid_paged_storage_order_bounds_and_long_prefix() {
        for stride in [1, 37, 4095] {
            let mut table = Registry::default();
            let mut seen = vec![false; LIMIT];
            for i in 0..LIMIT {
                let id = (i * stride) % LIMIT;
                let key: SymbolName = SymbolName::from(format!("uid-{id:04}"));
                let mut lookup = Search::new(&table);
                let Some(Position::Vacant(p, n)) = lookup.advance(&table, &key) else {
                    panic!("unexpected lookup");
                };
                let slot = table.reserve(p, n).unwrap();
                table.commit(slot, (key, Value::Object(id)));
                assert!(!seen[id]);
                seen[id] = true;
            }
            assert_eq!(table.iter().count(), LIMIT);
            for (i, (_, value)) in table.iter().enumerate() {
                assert_eq!(*value, Value::Object(i));
            }
            for (i, p) in table.pages.iter().enumerate() {
                let min = if i == 0 || i + 1 == table.pages.len() {
                    1
                } else {
                    PAGE / 2
                };
                assert!((min..=PAGE).contains(&p.len()));
            }
            assert!(table.pages.len() <= LIMIT / (PAGE / 2) + 1);
            let slots: usize = table.pages.iter().map(|p| p.capacity()).sum();
            let bytes = slots * core::mem::size_of::<Entry>()
                + table.pages.capacity() * core::mem::size_of::<Vec<Entry>>();
            #[cfg(feature = "std")]
            std::println!(
                "uid_storage stride={stride} pages={} slots={slots} reserved={bytes} flat={}",
                table.pages.len(),
                LIMIT * core::mem::size_of::<Entry>()
            );
            let flat = LIMIT * core::mem::size_of::<Entry>();
            assert!((flat..=flat + flat / 4).contains(&bytes));
        }
        let mut table = Registry::default();
        let key: SymbolName = SymbolName::from("界".repeat(8192));
        table.push((key.clone(), Value::Object(5)));
        let other: SymbolName = SymbolName::from(key.as_ref());
        let mut search = Search::new(&table);
        for part in 1..6 {
            assert!(search.advance(&table, &other).is_none());
            assert_eq!(search.offset, part * 4096);
        }
        assert!(matches!(
            search.advance(&table, &other),
            Some(Position::Found(Value::Object(5)))
        ));
    }
}
