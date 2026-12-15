//! 长序列的 pair 页。句柄保留每个元素的身份，连续 cdr 由页号和下标导出。
use super::{Heap, Object, Value};
use crate::{Error, ErrorKind, Result, SourceSpan};
use alloc::{boxed::Box, vec::Vec};

pub(crate) const PAGE_TAG: usize = 1 << (usize::BITS - 1);
const WIDTH: usize = 256;
const WORDS: usize = WIDTH / 32;
type Bits = [u32; WORDS];

fn bit(cell: usize) -> u32 {
    1 << (cell % 32)
}
fn contains(bits: &Bits, cell: usize) -> bool {
    bits[cell / 32] & bit(cell) != 0
}
fn handle(page: usize, cell: usize) -> Value {
    Value::Object(PAGE_TAG | (page * WIDTH + cell))
}
fn parts(id: usize) -> (usize, usize) {
    ((id & !PAGE_TAG) / WIDTH, id % WIDTH)
}
fn capacity() -> Error {
    Error::allocation_failed("Pair page allocation failed")
}

// 共享同一标识符的存储可以常数时间判断；内容相同的独立字符串也可分别保存。
fn same_storage(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Symbol(left), Value::Symbol(right)) => crate::heap::SymbolName::ptr_eq(left, right),
        _ => left == right,
    }
}

struct Edit {
    cell: u8,
    car: Value,
    cdr: Value,
    source: Option<Box<SourceSpan>>,
}

struct Page {
    first_car: Value,
    base_tail: Value,
    end: usize,
    live: Bits,
    marked: Bits,
    epoch: u32,
    edits: Vec<Edit>,
}

impl Page {
    fn field_values(&self, page: usize, cell: usize) -> (&Value, Value) {
        if let Ok(index) = self
            .edits
            .binary_search_by_key(&(cell as u8), |edit| edit.cell)
        {
            let edit = &self.edits[index];
            return (&edit.car, edit.cdr.clone());
        }
        let cdr = if cell == 0 {
            self.base_tail.clone()
        } else {
            handle(page, cell - 1)
        };
        (&self.first_car, cdr)
    }

    fn edit(
        &mut self,
        page: usize,
        cell: usize,
        charge: impl FnOnce() -> Result<()>,
    ) -> Result<&mut Edit> {
        let index = match self
            .edits
            .binary_search_by_key(&(cell as u8), |edit| edit.cell)
        {
            Ok(index) => {
                charge()?;
                index
            }
            Err(index) => {
                let (car, cdr) = self.field_values(page, cell);
                let edit = Edit {
                    cell: cell as u8,
                    car: car.clone(),
                    cdr,
                    source: None,
                };
                self.edits.try_reserve(1).map_err(|_| capacity())?;
                charge()?;
                self.edits.insert(index, edit);
                index
            }
        };
        Ok(&mut self.edits[index])
    }
}

#[derive(Default)]
pub(super) struct Pages {
    entries: Vec<Option<Page>>,
    free: Vec<usize>,
}

impl Pages {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn page(&self, id: usize) -> Option<(&Page, usize)> {
        let (page, cell) = parts(id);
        let block = self.entries.get(page)?.as_ref()?;
        contains(&block.live, cell).then_some((block, cell))
    }

    pub(super) fn exists(&self, id: usize) -> bool {
        self.page(id).is_some()
    }

    pub(super) fn source(&self, id: usize) -> Option<&SourceSpan> {
        let (block, cell) = self.page(id)?;
        block
            .edits
            .binary_search_by_key(&(cell as u8), |edit| edit.cell)
            .ok()
            .and_then(|index| block.edits[index].source.as_deref())
    }

    pub(super) fn edit_fields(&mut self, id: usize, car: Value, cdr: Value) -> Result<()> {
        let edit = self.edit(id, || Ok(()))?;
        edit.car = car;
        edit.cdr = cdr;
        Ok(())
    }

    fn edit(&mut self, id: usize, charge: impl FnOnce() -> Result<()>) -> Result<&mut Edit> {
        let (index, cell) = parts(id);
        self.entries
            .get_mut(index)
            .and_then(Option::as_mut)
            .filter(|page| contains(&page.live, cell))
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Retired heap reference"))?
            .edit(index, cell, charge)
    }

    fn prepend(
        &mut self,
        car: Value,
        cdr: Value,
        charge: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        if let Value::Object(id) = cdr {
            if id & PAGE_TAG != 0 {
                let (index, cell) = parts(id);
                if let Some(page) = self.entries[index].as_mut() {
                    if page.end == cell + 1 && page.end < WIDTH {
                        let next = page.end;
                        let different = !same_storage(&car, &page.first_car);
                        if different {
                            page.edits.try_reserve(1).map_err(|_| capacity())?;
                        }
                        charge()?;
                        if different {
                            page.edits.push(Edit {
                                cell: next as u8,
                                car,
                                cdr,
                                source: None,
                            });
                        }
                        page.live[next / 32] |= bit(next);
                        page.end += 1;
                        return Ok(handle(index, next));
                    }
                }
            }
        }
        let mut page = Page {
            first_car: car,
            base_tail: cdr,
            end: 1,
            live: [0; WORDS],
            marked: [0; WORDS],
            epoch: 0,
            edits: Vec::new(),
        };
        page.live[0] = 1;
        let index = if let Some(&index) = self.free.last() {
            charge()?;
            self.free.pop();
            self.entries[index] = Some(page);
            index
        } else {
            let index = self.entries.len();
            if index >= PAGE_TAG / WIDTH {
                return Err(capacity());
            }
            self.entries.try_reserve(1).map_err(|_| capacity())?;
            self.free.try_reserve(index + 1).map_err(|_| capacity())?;
            charge()?;
            self.entries.push(Some(page));
            index
        };
        Ok(handle(index, 0))
    }

    pub(super) fn trace(
        &mut self,
        id: usize,
        epoch: u32,
        roots: &mut impl super::TraceSink<Value>,
    ) {
        let (index, cell) = parts(id);
        let Some(page) = self.entries[index].as_mut() else {
            return;
        };
        if !contains(&page.live, cell) {
            return;
        }
        if page.epoch != epoch {
            page.epoch = epoch;
            page.marked.fill(0);
        }
        if contains(&page.marked, cell) {
            return;
        }
        page.marked[cell / 32] |= bit(cell);
        let (car, cdr) = page.field_values(index, cell);
        if matches!(cdr, Value::Object(_)) {
            roots.push(cdr);
        }
        if matches!(car, Value::Object(_)) {
            roots.push(car.clone());
        }
    }

    pub(super) fn clear_epoch_block(&mut self, start: usize) -> Option<usize> {
        let end = start.saturating_add(64).min(self.entries.len());
        for page in self.entries[start..end].iter_mut().flatten() {
            page.epoch = 0;
        }
        (end < self.entries.len()).then_some(end)
    }

    // A page has at most 256 cells and edits. It is the bounded sweep unit.
    pub(super) fn sweep_page(
        &mut self,
        index: usize,
        epoch: u32,
        count: &mut usize,
        bytes: &mut usize,
    ) -> bool {
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        let Some(page) = entry else { return true };
        if page.epoch != epoch {
            page.marked.fill(0);
        }
        let dead: usize = page
            .live
            .iter()
            .zip(&page.marked)
            .map(|(live, marked)| (live & !marked).count_ones() as usize)
            .sum();
        *count -= dead;
        *bytes -= dead * core::mem::size_of::<Object>();
        page.live = page.marked;
        page.edits.retain(|edit| {
            let kept = contains(&page.live, edit.cell as usize);
            if !kept && edit.source.is_some() {
                *bytes -= core::mem::size_of::<SourceSpan>() + 32;
            }
            kept
        });
        let live = page
            .live
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>();
        if page.edits.len() == live {
            page.first_car = Value::Nil;
        }
        if !contains(&page.live, 0) || page.edits.first().is_some_and(|edit| edit.cell == 0) {
            page.base_tail = Value::Nil;
        }
        if live == 0 {
            *entry = None;
            self.free.push(index);
        }
        true
    }
}

impl Heap {
    pub(super) fn set_page_source(&mut self, id: usize, source: &SourceSpan) -> Result<()> {
        if self.pages.source(id).is_some() {
            let edit = self.pages.edit(id, || Ok(()))?;
            *edit.source.as_deref_mut().expect("existing source") = source.clone();
            return Ok(());
        }
        let bytes = core::mem::size_of::<SourceSpan>() + 32;
        if bytes > self.max_bytes.saturating_sub(self.bytes) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed source metadata limit exceeded",
            ));
        }
        if let Some(budget) = &self.budget {
            budget.check_allocation(bytes as u64)?;
        }
        let owned = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(source.clone())
            .map_err(|_| Error::allocation_failed("Source metadata allocation failed"))?;
        let edit = self.pages.edit(id, || {
            self.budget
                .as_ref()
                .map_or(Ok(()), |budget| budget.allocate(bytes as u64))
        })?;
        edit.source = Some(owned);
        self.bytes += bytes;
        Ok(())
    }

    pub(crate) fn sequence_pair(&mut self, car: Value, cdr: Value) -> Result<Value> {
        self.collection_dirty = true;
        let bytes = core::mem::size_of::<Object>();
        self.check_new_object(bytes, 32)?;
        let value = self.pages.prepend(car, cdr, || {
            self.budget.as_ref().map_or(Ok(()), |b| b.allocate(32))
        })?;
        self.live += 1;
        self.bytes += bytes;
        Ok(value)
    }

    pub(crate) fn pair_fields(&self, value: &Value) -> Option<(&Value, Value, bool)> {
        if let Value::Object(id) = value {
            if id & PAGE_TAG != 0 {
                let (page, cell) = self.pages.page(*id)?;
                let (car, cdr) = page.field_values(parts(*id).0, cell);
                return Some((car, cdr, true));
            }
        }
        match self.get_optional(value)? {
            Object::Pair(car, cdr, mutable) => Some((car, cdr.clone(), *mutable)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn shared_suffix_traces_only_live_cells_across_page_and_slot_boundaries() {
        let mut heap = Heap::new(2000, 4 << 20);
        let tag = heap.alloc(Object::Eof).unwrap();
        let mut tail = Value::Nil;
        let mut interior = Value::Nil;
        for index in 0..700 {
            tail = heap.sequence_pair(tag.clone(), tail).unwrap();
            if index == 512 {
                interior = tail.clone();
            }
        }
        let a = heap
            .alloc(Object::Pair(Value::Nil, interior.clone(), true))
            .unwrap();
        let b = heap
            .sequence_pair(Value::Character('x'), interior.clone())
            .unwrap();
        heap.replace(&interior, Object::Pair(a.clone(), b.clone(), true))
            .unwrap();
        let span = crate::SourceText::new("pages.ss", "x").span(0, 1);
        heap.set_source(&interior, Some(&span)).unwrap();
        heap.collect(vec![a.clone()]);
        assert_eq!(heap.live, 3);
        assert!(heap.get_optional(&tail).is_none());
        assert!(heap.get_optional(&tag).is_none());
        assert_eq!(heap.source(&interior), Some(&span));
        assert!(
            matches!(heap.pair_fields(&b), Some((Value::Character('x'), v, true)) if v == interior)
        );
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
        let reused = heap.sequence_pair(Value::Nil, Value::Nil).unwrap();
        assert!(heap.source(&reused).is_none());
        assert_eq!(heap.pages.entries.len(), 4);
    }

    #[test]
    fn rejected_source_metadata_keeps_a_uniform_page_compact() {
        let mut heap = Heap::new(512, 512 * core::mem::size_of::<Object>());
        let mut tail = Value::Nil;
        for _ in 0..256 {
            tail = heap.sequence_pair(Value::Nil, tail).unwrap();
        }
        heap.max_bytes = heap.bytes;
        let span = crate::SourceText::new("source.ss", "x").span(0, 1);
        let initial = heap.bytes;
        for cell in 0..256 {
            let pair = handle(0, cell);
            assert_eq!(
                heap.set_source(&pair, Some(&span)).unwrap_err().kind,
                ErrorKind::Resource
            );
            assert!(heap.source(&pair).is_none());
        }
        assert_eq!(heap.bytes, initial);
        assert!(heap.pages.entries[0].as_ref().unwrap().edits.is_empty());
        heap.max_bytes += core::mem::size_of::<SourceSpan>() + 32;
        heap.set_source(&tail, Some(&span)).unwrap();
        assert_eq!(heap.source(&tail), Some(&span));
        heap.collect(vec![]);
        assert_eq!(heap.bytes, 0);
    }

    #[test]
    fn rejected_append_and_page_creation_do_not_change_the_graph_or_ledger() {
        let mut pages = Pages::default();
        let initial = Value::Boolean(true);
        let mut tail = pages
            .prepend(initial.clone(), Value::Nil, || Ok(()))
            .unwrap();
        let reject = || Err(Error::new(ErrorKind::Resource, "denied"));
        assert!(
            pages
                .prepend(Value::Character('x'), tail.clone(), reject)
                .is_err()
        );
        assert_eq!(pages.entries[0].as_ref().unwrap().end, 1);
        assert!(pages.entries[0].as_ref().unwrap().edits.is_empty());
        for _ in 1..WIDTH {
            tail = pages.prepend(initial.clone(), tail, || Ok(())).unwrap();
        }
        assert!(
            pages
                .prepend(initial.clone(), tail.clone(), reject)
                .is_err()
        );
        assert_eq!(pages.entries.len(), 1);
        assert_eq!(
            pages.prepend(initial, tail, || Ok(())).unwrap(),
            handle(1, 0)
        );
    }

    #[test]
    fn interrupted_paged_trace_can_collect_again_after_epoch_wrap() {
        let mut heap = Heap::new(2000, 4 << 20);
        let mut tail = Value::Nil;
        for _ in 0..900 {
            tail = heap.sequence_pair(Value::Nil, tail).unwrap();
        }
        let token = crate::Cancellation::after_polls(4).0;
        let run = heap.collect_with_code(
            vec![tail.clone()].into(),
            super::super::Worklist::new(),
            &[],
            Some(&token),
        );
        assert_eq!(run.unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(heap.live, 900);
        heap.mark_epoch = u32::MAX;
        heap.collect(vec![tail]);
        assert_eq!(heap.live, 900);
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }
}

#[cfg(test)]
mod language_tests {
    use crate::Vm;

    #[test]
    fn scheme_can_mutate_share_compare_print_and_hash_paged_pairs() {
        let mut vm = Vm::default();
        vm.eval("(define xs (vector->list (make-vector 520 'same))) (define ys (list-tail xs 517)) (define plain (list 'same 'same 'same))").unwrap();
        assert_eq!(vm.eval("(list (pair? ys) (eq? ys (list-tail xs 517)) (equal? ys plain) (= (equal-hash ys) (equal-hash plain)) (car ys) (cadr ys))").unwrap().values,["(#t #t #t #t same same)"]);
        let root = vm.eval("ys").unwrap().objects.remove(0);
        assert!(vm.value_is_mutable(&root).unwrap());
        assert_eq!(vm.write_value(&root).unwrap(), "(same same same)");
        assert_eq!(
            vm.eval("(set-car! ys 'x) (list-ref xs 517)")
                .unwrap()
                .values,
            ["x"]
        );
        let tail = vm.pair_cdr(&root).unwrap();
        vm.set_pair_cdr(&tail, &root).unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(list (list? xs) (eq? ys (cddr ys)))")
                .unwrap()
                .values,
            ["(#f #t)"]
        );
        let nil = vm.eval("'()").unwrap().objects.remove(0);
        vm.set_pair_cdr(&tail, &nil).unwrap();
        assert_eq!(
            vm.eval("(list (length xs) (list->vector ys) (reverse ys))")
                .unwrap()
                .values,
            ["(519 #(x same) (same x))"]
        );
    }

    #[test]
    fn nonuniform_pages_roundtrip_at_page_boundaries_and_evaluate_as_code() {
        let mut vm = Vm::default();
        vm.eval("(define v (make-vector 513 #f)) (define xs (begin (do ((i 0 (+ i 1))) ((= i 513)) (vector-set! v i i)) (vector->list v)))").unwrap();
        assert_eq!(vm.eval("(and (equal? v (list->vector xs)) (= (list-ref xs 255) 255) (= (list-ref xs 256) 256) (= (list-ref xs 512) 512))").unwrap().values,["#t"]);
        vm.eval("(define form (cons '+ xs))").unwrap();
        assert_eq!(
            vm.eval("(eval form (environment '(rnrs)))").unwrap().values,
            ["131328"]
        );
    }
}
