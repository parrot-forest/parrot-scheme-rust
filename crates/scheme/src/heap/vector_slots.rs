//! A vector-fill! becomes visible in one step. Old slots own their
//! original symbols until their page is overwritten or retired.
use super::Value;
use alloc::vec::Vec;

pub(super) const PAGE: usize = 256;
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(crate) struct VectorSlots {
    raw: Vec<Value>,
    // Zero means materialized. During retirement, reads of untouched pages
    // see the committed value, even if the host changes slot zero.
    first_old: usize,
    fill: Value,
    edited: Vec<u64>,
}
impl From<Vec<Value>> for VectorSlots {
    fn from(raw: Vec<Value>) -> Self {
        Self {
            raw,
            first_old: 0,
            fill: Value::Unspecified,
            edited: Vec::new(),
        }
    }
}
impl VectorSlots {
    pub(super) fn into_buffer(self) -> Vec<Value> {
        debug_assert_eq!(self.first_old, 0);
        self.raw
    }
    pub(crate) fn len(&self) -> usize {
        self.raw.len()
    }
    pub(crate) fn remap_values(&mut self, mut f: impl FnMut(&mut Value)) {
        for item in &mut self.raw {
            f(item);
        }
        f(&mut self.fill);
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    pub(crate) fn capacity(&self) -> usize {
        self.raw.capacity()
    }
    #[cfg(test)]
    pub(crate) fn as_ptr(&self) -> *const Value {
        self.raw.as_ptr()
    }
    pub(crate) fn first(&self) -> Option<&Value> {
        self.raw.first()
    }
    pub(crate) fn get(&self, index: usize) -> Option<&Value> {
        if index >= self.len() {
            return None;
        }
        Some(&self[index])
    }
    pub(crate) fn iter(&self) -> VectorIter<'_> {
        let mut iter = VectorIter::from_slice(&self.raw);
        if self.first_old != 0 {
            iter.pending = Some(self);
        }
        iter
    }
    pub(crate) fn materialized(&self) -> &[Value] {
        assert_eq!(self.first_old, 0);
        &self.raw
    }
    pub(super) fn begin(&mut self, value: Value) -> bool {
        if self.is_empty() {
            return false;
        }
        let n = self.len().min(PAGE);
        self.raw[..n].fill(value.clone());
        if n == self.len() {
            return false;
        }
        self.first_old = n;
        self.fill = value;
        true
    }
    fn edited(&self, index: usize) -> bool {
        let page = index / PAGE;
        self.edited
            .get(page / 64)
            .is_some_and(|word| word & (1 << (page % 64)) != 0)
    }
    pub(super) fn edit_bytes(&self) -> usize {
        self.edited.capacity() * 8
    }
    pub(super) fn set(
        &mut self,
        index: usize,
        value: Value,
        available: usize,
        budget: Option<&crate::resources::ResourceBudget>,
    ) -> crate::Result<usize> {
        if index >= self.len() {
            return Err(crate::Error::try_message(
                crate::ErrorKind::Range,
                "Vector index out of bounds",
            ));
        }
        let before = self.edit_bytes();
        if self.first_old != 0 && index >= self.first_old && !self.edited(index) {
            // Only a host edit while a logical fill is draining needs a bitmap.
            if self.edited.is_empty() {
                let words = self.len().div_ceil(PAGE * 64);
                let exhausted =
                    || crate::Error::allocation_failed("Vector edit bitmap allocation failed");
                if words > available / 8 {
                    return Err(exhausted());
                }
                if let Some(budget) = budget {
                    budget.check_allocation((words * 8) as u64)?;
                }
                let mut map = Vec::new();
                map.try_reserve_exact(words).map_err(|_| exhausted())?;
                if map.capacity() > available / 8 {
                    return Err(exhausted());
                }
                if let Some(budget) = budget {
                    budget.allocate((map.capacity() * 8) as u64)?;
                }
                map.resize(words, 0);
                self.edited = map;
            }
            let page = index / PAGE;
            let start = page * PAGE;
            let end = (start + PAGE).min(self.len());
            self.raw[start..end].fill(self.fill.clone());
            self.edited[page / 64] |= 1 << (page % 64);
        }
        self.raw[index] = value;
        Ok(self.edit_bytes() - before)
    }
    pub(super) fn advance(&mut self) -> bool {
        if self.first_old == 0 {
            return false;
        }
        let end = self.first_old.saturating_add(PAGE).min(self.len());
        if !self.edited(self.first_old) {
            self.raw[self.first_old..end].fill(self.fill.clone());
        }
        self.first_old = if end == self.len() { 0 } else { end };
        if self.first_old == 0 {
            self.fill = Value::Unspecified;
            self.edited = Vec::new();
        }
        self.first_old != 0
    }
    #[cfg(test)]
    pub(super) fn writable(&mut self) -> &mut [Value] {
        assert_eq!(self.first_old, 0);
        &mut self.raw
    }
    pub(super) fn retire(&mut self) -> bool {
        self.raw.truncate(self.len().saturating_sub(64));
        self.is_empty()
    }
}
#[derive(Clone)]
pub(crate) struct VectorIter<'a> {
    values: &'a [Value],
    pending: Option<&'a VectorSlots>,
    range: core::ops::Range<usize>,
}
impl<'a> VectorIter<'a> {
    pub(crate) fn from_slice(values: &'a [Value]) -> Self {
        Self {
            values,
            pending: None,
            range: 0..values.len(),
        }
    }
    fn at(&self, index: usize) -> &'a Value {
        match self.pending {
            Some(slots) => &slots[index],
            None => &self.values[index],
        }
    }
}
impl<'a> Iterator for VectorIter<'a> {
    type Item = &'a Value;
    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().map(|i| self.at(i))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
}
impl DoubleEndedIterator for VectorIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|i| self.at(i))
    }
}
impl ExactSizeIterator for VectorIter<'_> {}
impl<'a> IntoIterator for &'a VectorSlots {
    type Item = &'a Value;
    type IntoIter = VectorIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
#[cfg(test)]
impl PartialEq<Vec<Value>> for VectorSlots {
    fn eq(&self, other: &Vec<Value>) -> bool {
        self.iter().eq(other)
    }
}
impl core::ops::Index<usize> for VectorSlots {
    type Output = Value;
    fn index(&self, index: usize) -> &Value {
        if self.first_old != 0 && index >= self.first_old && !self.edited(index) {
            assert!(index < self.len());
            &self.fill
        } else {
            &self.raw[index]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_edits_only_materialize_one_page_and_account_for_metadata() {
        let n = 32771usize;
        let old = triomphe::Arc::<str>::from("host-edit");
        let mut heap = crate::heap::Heap::new(128, 4 << 20);
        let mut items = alloc::vec![Value::Symbol(old.clone().into());n];
        let vector = heap.alloc_vector(&mut items, true).unwrap();
        heap.commit_vector_fill(&vector, Value::Boolean(true))
            .unwrap();
        let initial = heap.bytes;
        let limit = heap.max_bytes;
        heap.max_bytes = initial;
        assert!(
            heap.set_vector_element(&vector, 16385, Value::Boolean(false))
                .is_err()
        );
        assert_eq!(heap.bytes, initial);
        let crate::heap::Object::Vector(table, _) = heap.get(&vector).unwrap() else {
            panic!()
        };
        assert!(table.iter().all(|v| v == &Value::Boolean(true)));
        heap.max_bytes = limit;
        for (index, expected) in [(0, 0), (256, 256), (257, 0), (16385, 256), (32770, 3)] {
            let before = triomphe::Arc::strong_count(&old);
            heap.set_vector_element(&vector, index, Value::Boolean(false))
                .unwrap();
            let count = before - triomphe::Arc::strong_count(&old);
            #[cfg(feature = "std")]
            std::println!(
                "index={index} retired={count} bytes={}",
                heap.bytes - initial
            );
            assert_eq!(count, expected);
        }
        assert_eq!(heap.bytes - initial, 24);
        while heap.advance_vector_fill() {}
        assert_eq!(heap.bytes, initial);
        let crate::heap::Object::Vector(table, _) = heap.get(&vector).unwrap() else {
            panic!()
        };
        for (index, v) in table.iter().enumerate() {
            assert_eq!(
                v,
                &Value::Boolean(![0, 256, 257, 16385, 32770].contains(&index))
            );
        }
        assert_eq!(triomphe::Arc::strong_count(&old), 1);
    }
    use crate::{ErrorKind, RunState, Vm};
    use alloc::{format, vec};
    #[test]
    fn edit_budget_is_charged_once_and_denial_preserves_pending_pages() {
        let mut heap = crate::heap::Heap::new(32, 4 << 20);
        let vector = heap
            .alloc_vector(&mut vec![Value::Nil; 32771], true)
            .unwrap();
        let initial = heap.bytes;
        heap.commit_vector_fill(&vector, Value::Boolean(true))
            .unwrap();
        for limit in [23, 24] {
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: limit,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: 100,
            })
            .unwrap();
            heap.budget = Some(budget.clone());
            let result = heap.set_vector_element(&vector, 16385, Value::Nil);
            if limit == 23 {
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                assert_eq!(heap.bytes, initial);
                let crate::heap::Object::Vector(slots, _) = heap.get(&vector).unwrap() else {
                    panic!()
                };
                assert!(slots.iter().all(|v| *v == Value::Boolean(true)));
                assert_eq!(budget.usage().allocation_bytes, 0);
            } else {
                result.unwrap();
                heap.set_vector_element(&vector, 32770, Value::Nil).unwrap();
                assert_eq!(budget.usage().allocation_bytes, 24);
                assert_eq!(heap.bytes, initial + 24);
            }
        }
        while heap.advance_vector_fill() {}
        assert_eq!(heap.bytes, initial);
        heap.collect(vec![]);
        assert_eq!(heap.bytes, 0);
    }
    #[test]
    fn sweep_discards_pending_fill_before_slot_reuse() {
        let mut heap = crate::heap::Heap::new(32, 4 << 20);
        let mut items = vec![Value::Nil; 32771];
        let vector = heap.alloc_vector(&mut items, true).unwrap();
        let initial = heap.bytes;
        heap.commit_vector_fill(&vector, vector.clone()).unwrap();
        heap.set_vector_element(&vector, 16385, Value::Boolean(true))
            .unwrap();
        heap.collect(vec![vector.clone()]);
        assert_eq!(heap.bytes, initial + 24);
        let crate::heap::Object::Vector(slots, _) = heap.get(&vector).unwrap() else {
            panic!()
        };
        assert_eq!(slots[32770], vector);
        assert_eq!(slots[16385], Value::Boolean(true));
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
        assert_eq!(heap.filling, None);
        let next = heap.alloc_vector(&mut vec![Value::Nil; 512], true).unwrap();
        assert_eq!(next, vector);
        assert!(!heap.advance_vector_fill());
        let crate::heap::Object::Vector(slots, _) = heap.get(&next).unwrap() else {
            panic!()
        };
        assert!(slots.iter().all(|v| *v == Value::Nil));
    }
    #[test]
    fn fill_retains_buffer_and_releases_only_one_page_per_step() {
        for n in [0, 1, 255, 256, 257, 513, 32771] {
            let old = triomphe::Arc::<str>::from("old");
            let mut slots = VectorSlots::from(vec![Value::Symbol(old.clone().into()); n]);
            let address = slots.as_ptr();
            let mut pending = slots.begin(Value::Boolean(true));
            let mut left = n.saturating_sub(PAGE);
            assert!(slots.iter().all(|x| x == &Value::Boolean(true)));
            assert_eq!(slots.iter().rev().count(), n);
            loop {
                assert_eq!(pending, left > 0);
                assert_eq!(triomphe::Arc::strong_count(&old), left + 1);
                assert_eq!(address, slots.as_ptr());
                if !pending {
                    break;
                }
                pending = slots.advance();
                left = left.saturating_sub(PAGE);
            }
        }
    }

    fn committed(vm: &mut Vm) -> crate::Root {
        let out = vm
            .eval("(define x (make-vector 1025 'old)) (define alias x) (define after #f) x")
            .unwrap();
        let root = out.objects[0].clone();
        vm.start("(begin (vector-fill! x 'new) (set! after #t))")
            .unwrap();
        for _ in 0..1000 {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            if vm.heap.filling.is_some() {
                return root;
            }
        }
        panic!("no committed vector");
    }

    #[test]
    fn aliases_and_gc_see_the_same_fill_on_every_page() {
        let mut vm = Vm::default();
        let root = committed(&mut vm);
        let expected = format!("#(new{})", " new".repeat(1024));
        let mut pages = 0;
        while vm.heap.filling.is_some() {
            assert!(pages < 5);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.write_value(&root).unwrap(), expected);
            assert_eq!(vm.export_value(&root).unwrap().write(), expected);
            assert!(!vm.debug_preview(&root).unwrap().contains("old"));
            for index in [0, 255, 256, 511, 512, 1024] {
                let value = vm.vector_ref(&root, index).unwrap();
                assert_eq!(vm.write_value(&value).unwrap(), "new");
            }
            let before = vm.statistics().instructions;
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert_eq!(vm.statistics().instructions, before);
            pages += 1;
        }
        assert_eq!(pages, 4);
        while vm.is_running() {
            vm.run_slice(100).unwrap();
        }
        assert_eq!(
            vm.eval("(list after (eq? alias x) (vector-ref alias 1024))")
                .unwrap()
                .values,
            ["(#t #t new)"]
        );
    }

    #[test]
    fn cancellation_after_commit_preserves_host_edits_and_aliases() {
        for index in [0, 1, 255, 256, 512, 1024] {
            let mut vm = Vm::default();
            let root = committed(&mut vm);
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert!(vm.heap.filling.is_some());
            vm.try_collect_garbage().unwrap();
            let changed = vm
                .import_value(&crate::Datum::Boolean(true), false)
                .unwrap();
            vm.set_vector_ref(&root, index, &changed).unwrap();
            let source = format!(
                "(list after (eq? x alias) (vector-ref alias {index}) (vector-ref x {}))",
                (index + 1) % 1025
            );
            assert_eq!(vm.eval(&source).unwrap().values, ["(#f #t #t new)"]);
            assert!(vm.heap.filling.is_none());
        }
    }
}
