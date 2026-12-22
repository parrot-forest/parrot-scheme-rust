use super::*;
use crate::compiler::syntax_rules::retirement::RetiredSyntax;

#[derive(Default, Debug, PartialEq, Eq, Clone)]
pub(super) struct FreeCodeSlots {
    words: Vec<u64>,
    count: usize,
}

impl FreeCodeSlots {
    pub(super) fn reserve(&mut self, slots: usize) -> Result<()> {
        let words = slots.div_ceil(64);
        self.words
            .try_reserve(words.saturating_sub(self.words.len()))
            .map_err(|_| Error::allocation_failed("GC code free slots allocation failed"))
    }
    pub(super) fn prepare_step(&mut self, slots: usize) -> bool {
        let end = slots.div_ceil(64);
        let next = end.min(self.words.len().saturating_add(64));
        if next > self.words.len() {
            self.words.resize(next, 0);
        }
        self.words.len() >= end
    }
    pub(super) fn prepare(&mut self, slots: usize) -> Result<()> {
        let words = slots.div_ceil(64);
        self.words
            .try_reserve(words.saturating_sub(self.words.len()))
            .map_err(|_| Error::allocation_failed("GC code free slots allocation failed"))?;
        self.words.resize(words, 0);
        Ok(())
    }

    fn contains(&self, slot: usize) -> bool {
        self.words
            .get(slot / 64)
            .is_some_and(|w| w & (1 << (slot % 64)) != 0)
    }

    fn release(&mut self, slot: usize) {
        let word = &mut self.words[slot / 64];
        let mask = 1 << (slot % 64);
        if *word & mask == 0 {
            *word |= mask;
            self.count += 1;
        }
    }

    fn remove(&mut self, slot: usize) {
        if self.contains(slot) {
            self.words[slot / 64] &= !(1 << (slot % 64));
            self.count -= 1;
        }
    }
}

// An interrupted sweep owns at most one detached function. Its slot can be
// reused immediately, including by compilation before the next collection.
pub(super) struct RetiredFunction {
    code: alloc::vec::IntoIter<Op>,
    locations: alloc::vec::IntoIter<Option<crate::SourceSpan>>,
    source: Option<RetiredSyntax>,
    params: alloc::vec::IntoIter<String>,
    locals: <crate::name_table::NameTable<String> as IntoIterator>::IntoIter,
}

impl From<Function> for RetiredFunction {
    fn from(function: Function) -> Self {
        Self {
            code: function.code.into_unique_ops().into_iter(),
            locations: function.locations.into_iter(),
            source: None,
            params: function.params.into_iter(),
            locals: function.locals.into_iter(),
        }
    }
}

impl RetiredFunction {
    const BATCH: usize = 64;

    fn workspace_bytes(&self) -> usize {
        self.source
            .as_ref()
            .map_or(0, RetiredSyntax::workspace_bytes)
    }
    // The same unit budget includes source graph nodes and their work links.
    // Complex code operands and source locations share the same syntax walker.
    fn release_step(&mut self, remaining: &mut usize, limit: usize) -> Result<bool> {
        fn release_items<I: ExactSizeIterator>(items: &mut I, remaining: &mut usize) {
            let count = items.len().min(*remaining);
            items.by_ref().take(count).for_each(drop);
            *remaining -= count;
        }
        while *remaining > 0 {
            if let Some(source) = &mut self.source {
                let done = source.advance(1, limit)?;
                *remaining -= 1;
                if done {
                    self.source = None;
                }
            } else if let Some(op) = self.code.next() {
                if RetiredSyntax::needs_op(&op) {
                    self.source = Some(RetiredSyntax::op(op));
                }
                *remaining -= 1;
            } else {
                break;
            }
        }
        while *remaining > 0 {
            if let Some(source) = &mut self.source {
                let done = source.advance(1, limit)?;
                *remaining -= 1;
                if done {
                    self.source = None;
                }
            } else if let Some(location) = self.locations.next() {
                self.source = location.and_then(|span| {
                    if span.origin.is_none() && span.expansion.is_none() {
                        None
                    } else {
                        Some(RetiredSyntax::location(span))
                    }
                });
                *remaining -= 1;
            } else {
                break;
            }
        }
        if self.source.is_none() && self.locations.len() == 0 {
            release_items(&mut self.params, remaining);
            release_items(&mut self.locals, remaining);
        }
        Ok(self.code.len() == 0
            && self.locations.len() == 0
            && self.source.is_none()
            && self.params.len() == 0
            && self.locals.len() == 0)
    }
}
impl Drop for RetiredFunction {
    fn drop(&mut self) {
        for op in self.code.by_ref() {
            drop(RetiredSyntax::op(op));
        }
        for span in self.locations.by_ref().flatten() {
            drop(RetiredSyntax::location(span));
        }
    }
}

/// Owned by the VM being swept; no cursor or borrowed bitmap escapes it.
/// `next` descends through aligned blocks, including live and vacant slots.
pub(super) struct CodeSweep {
    live: Vec<bool>,
    next: usize,
    block_start: Option<usize>,
    failed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum CodeSweepProgress {
    Pending,
    Complete,
    Invalidated,
}

// 宿主持有独占 VM 借用。中途取消或丢弃 future 时撤回已写入的连续槽及本批新库。
struct CodePublication<'a> {
    vm: &'a mut Vm,
    base: usize,
    old_len: usize,
    old_instructions: usize,
    functions_written: usize,
    initializers: &'a [(usize, Value)],
    initializers_written: usize,
    committed: bool,
}

impl Drop for CodePublication<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.vm.code_sweep_dirty = true;
        for (library, _) in &self.initializers[..self.initializers_written] {
            self.vm.control.library_initializers.remove(library);
        }
        let reused_end = self.old_len.min(self.base + self.functions_written);
        for index in self.base..reused_end {
            self.vm.functions[index] = Function::default();
            self.vm.free_functions.release(index);
        }
        self.vm.functions.truncate(self.old_len);
        self.vm.installed_instructions = self.old_instructions;
    }
}

impl Vm {
    fn retire_function_step(&mut self, remaining: &mut usize) -> Result<bool> {
        let retired = self
            .retiring_function
            .as_deref_mut()
            .and_then(Option::as_mut)
            .expect("detached function owner");
        let before = retired.workspace_bytes();
        let limit = self.heap.retirement_workspace_limit(before);
        let result = retired.release_step(remaining, limit);
        self.heap
            .update_retirement_workspace(before, retired.workspace_bytes());
        result
    }
    pub(super) fn code_base(&self, count: usize) -> Result<usize> {
        crate::arithmetic_slice::finish(
            self.code_base_sliced(count, &mut compiler::CompileSlice::new(NonZeroUsize::MAX)),
        )
    }

    pub(super) async fn code_base_sliced(
        &self,
        count: usize,
        slice: &mut compiler::CompileSlice,
    ) -> Result<usize> {
        if self.free_functions.count < count || self.free_functions.count == 0 {
            return Ok(self.functions.len());
        }
        let mut start = 0;
        let mut length = 0;
        for (index, &word) in self.free_functions.words.iter().enumerate() {
            slice.step(&self.cancellation).await?;
            self.cancellation.check()?;
            let mut bits = word;
            while bits != 0 {
                let slot = index * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if length == 0 || slot != start + length {
                    start = slot;
                    length = 0;
                }
                length += 1;
                if length >= count {
                    return Ok(start);
                }
            }
        }
        Ok(self.functions.len())
    }

    pub(super) fn next_code_epoch(&mut self) -> Result<usize> {
        let epoch = self.code_epoch;
        self.code_epoch = epoch.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Compiled syntax identity exhausted")
        })?;
        Ok(epoch)
    }

    pub(super) fn insert_code(&mut self, base: usize, functions: Vec<Function>) {
        for (offset, function) in functions.into_iter().enumerate() {
            self.insert_code_at(base + offset, function);
        }
    }

    fn insert_code_at(&mut self, id: usize, function: Function) {
        self.code_sweep_dirty = true;
        self.installed_instructions += function.code.len();
        if id < self.functions.len() {
            self.free_functions.remove(id);
            self.functions[id] = function;
        } else {
            self.functions.push(function);
        }
    }

    pub(super) async fn publish_code_sliced(
        &mut self,
        base: usize,
        functions: Vec<Function>,
        initializers: Vec<(usize, Value)>,
        slice: &mut compiler::CompileSlice,
    ) -> Result<()> {
        self.control
            .library_initializers
            .try_reserve(initializers.len())?;
        let mut pending = CodePublication {
            old_len: self.functions.len(),
            old_instructions: self.installed_instructions,
            vm: self,
            base,
            functions_written: 0,
            initializers: &initializers,
            initializers_written: 0,
            committed: false,
        };
        for function in functions {
            slice.step(&pending.vm.cancellation).await?;
            pending
                .vm
                .insert_code_at(base + pending.functions_written, function);
            pending.functions_written += 1;
        }
        for (library, value) in &initializers {
            slice.step(&pending.vm.cancellation).await?;
            pending
                .vm
                .control
                .library_initializers
                .insert_reserved(*library, value.clone());
            pending.initializers_written += 1;
        }
        pending.committed = true;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn sweep_code(
        &mut self,
        live: Vec<bool>,
        token: Option<&crate::Cancellation>,
    ) -> Result<()> {
        self.begin_code_sweep(live)?;
        let result = (|| loop {
            match self.advance_code_sweep(token)? {
                CodeSweepProgress::Pending => {}
                CodeSweepProgress::Complete => return Ok(()),
                CodeSweepProgress::Invalidated => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Code sweep invalidated",
                    ));
                }
            }
        })();
        // Detached payload belongs to the VM even when a mark plan is discarded.
        self.code_sweep = None;
        result
    }

    pub(super) fn begin_code_sweep(&mut self, mut live: Vec<bool>) -> Result<()> {
        self.code_sweep = None;
        if live.len() < self.functions.len() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Incomplete code mark table",
            ));
        }
        // A cancelled old sweep may already have removed a suffix. Re-marked
        // callers normally pass the exact length; no missing slot is invented.
        live.truncate(self.functions.len());
        self.free_functions.prepare(self.functions.len())?;
        if self.retiring_function.is_none() {
            let slot =
                <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(None)
                    .map_err(|_| {
                        Error::allocation_failed("Code sweep retirement slot allocation failed")
                    })?;
            self.retiring_function = Some(slot);
        }
        self.code_sweep = Some(CodeSweep {
            next: live.len(),
            live,
            block_start: None,
            failed: false,
        });
        self.code_sweep_dirty = false;
        Ok(())
    }

    /// One call visits at most 64 code slots and releases at most 64 payload
    /// items. Live/empty slots count too. Publication invalidates the old bitmap
    /// even when a reused slot leaves the function table length unchanged.
    pub(super) fn advance_code_sweep(
        &mut self,
        token: Option<&crate::Cancellation>,
    ) -> Result<CodeSweepProgress> {
        let mut sweep = self
            .code_sweep
            .take()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "No active code sweep"))?;
        let result = (|| {
            if sweep.failed {
                return Err(Error::try_message(ErrorKind::State, "Failed code sweep"));
            }
            if self.code_sweep_dirty {
                return Ok(CodeSweepProgress::Invalidated);
            }
            if let Some(token) = token {
                token.check()?;
            }
            let mut remaining = RetiredFunction::BATCH;
            if sweep.block_start.is_none() {
                // Finish an object detached by a previous collection before
                // consuming this attempt's mark table. It is never dropped on
                // cancellation, restart or code-slot reuse.
                if self.retiring_function.as_deref().is_some_and(Option::is_some) {
                    if self.retire_function_step(&mut remaining)? {
                        *self.retiring_function.as_deref_mut().unwrap() = None;
                    }
                    let none_retiring = self
                        .retiring_function
                        .as_deref()
                        .is_none_or(Option::is_none);
                    return Ok(if none_retiring && sweep.next == 0 {
                        CodeSweepProgress::Complete
                    } else {
                        CodeSweepProgress::Pending
                    });
                }
                if sweep.next == 0 {
                    return Ok(CodeSweepProgress::Complete);
                }
                sweep.block_start = Some((sweep.next - 1) / 64 * 64);
            }
            loop {
                if self.retiring_function.as_deref().is_some_and(Option::is_some) {
                    if !self.retire_function_step(&mut remaining)? {
                        return Ok(CodeSweepProgress::Pending);
                    }
                    *self.retiring_function.as_deref_mut().unwrap() = None;
                }
                if Some(sweep.next) == sweep.block_start {
                    sweep.block_start = None;
                    return Ok(if sweep.next == 0 {
                        CodeSweepProgress::Complete
                    } else {
                        CodeSweepProgress::Pending
                    });
                }
                sweep.next -= 1;
                let id = sweep.next;
                if sweep.live[id] {
                    continue;
                }
                let function = if id + 1 == self.functions.len() {
                    self.free_functions.remove(id);
                    self.functions.pop().expect("existing suffix slot")
                } else if !self.free_functions.contains(id) {
                    self.free_functions.release(id);
                    core::mem::take(&mut self.functions[id])
                } else {
                    continue;
                };
                self.installed_instructions -= function.code.len();
                *self
                    .retiring_function
                    .as_deref_mut()
                    .expect("code sweep retirement slot pre-allocated") =
                    Some(RetiredFunction::from(function));
            }
        })();
        if result.is_err() || matches!(result, Ok(CodeSweepProgress::Invalidated)) {
            sweep.failed = true;
        }
        if !matches!(result, Ok(CodeSweepProgress::Complete)) {
            self.code_sweep = Some(sweep);
        }
        self.stats.code_slots = self.functions.len();
        self.stats.code_functions = self.functions.len() - self.free_functions.count;
        self.stats.code_instructions = self.installed_instructions;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliced_code_sweep_bounds_live_and_vacant_slot_scans() {
        let mut vm = Vm::default();
        let start = vm.functions.len();
        vm.insert_code(start, vec![Function::default(); 4096]);
        vm.free_functions.prepare(vm.functions.len()).unwrap();
        for id in (start..vm.functions.len()).step_by(2) {
            vm.free_functions.release(id);
        }
        let before = (
            vm.functions.len(),
            vm.free_functions.count,
            vm.installed_instructions,
        );
        let mut live = vec![true; vm.functions.len()];
        for id in (start..vm.functions.len()).step_by(2) {
            live[id] = false;
        }
        vm.begin_code_sweep(live).unwrap();
        let mut rounds = 0;
        loop {
            let before_next = vm.code_sweep.as_ref().unwrap().next;
            let status = vm.advance_code_sweep(None).unwrap();
            let next = vm.code_sweep.as_ref().map_or(0, |s| s.next);
            assert!(before_next - next <= 64);
            rounds += 1;
            assert_eq!(
                before,
                (
                    vm.functions.len(),
                    vm.free_functions.count,
                    vm.installed_instructions
                )
            );
            if status == CodeSweepProgress::Complete {
                break;
            }
            assert_eq!(status, CodeSweepProgress::Pending);
        }
        assert!(rounds >= 64);
        assert_eq!(
            vm.advance_code_sweep(None).unwrap_err().kind,
            ErrorKind::State
        );
    }

    #[test]
    fn sliced_retirement_resumes_across_all_fields_without_releasing_other_owners() {
        use triomphe::Arc;
        let mut vm = Vm::default();
        let survivor = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
        let marker = Arc::new(Vec::new());
        let span = crate::SourceText::new("sliced.ss", "x").span(0, 1);
        let source = span.source.clone().unwrap();
        let source_refs = source.strong_count();
        let start = vm.functions.len();
        vm.insert_code(
            start,
            vec![Function {
                code: vec![
                    Op::BindValues {
                        function: 0,
                        groups: marker.clone(),
                        tail: false
                    };
                    4096
                ]
                .into(),
                locations: vec![Some(span); 513],
                params: vec![String::from("p"); 257],
                locals: (0..259)
                    .map(|i| (format!("p{i}"), String::from("p")))
                    .collect(),
                ..Default::default()
            }],
        );
        let mut live = vec![true; vm.functions.len()];
        live[start] = false;
        vm.begin_code_sweep(live).unwrap();
        assert_eq!(
            vm.advance_code_sweep(None).unwrap(),
            CodeSweepProgress::Pending
        );
        assert_eq!(Arc::strong_count(&marker), 1 + 4096 - 64);
        assert_eq!(source.strong_count(), source_refs + 512);
        let mut remaining = 4096 + 513 + 257 + 259 - 64;
        while vm.code_sweep.is_some() {
            let status = vm.advance_code_sweep(None).unwrap();
            let now = vm
                .retiring_function
                .as_deref()
                .and_then(Option::as_ref)
                .map_or(0, |r| {
                    r.code.len() + r.locations.len() + r.params.len() + r.locals.len()
                });
            assert!(remaining - now <= 64);
            remaining = now;
            assert!(matches!(
                status,
                CodeSweepProgress::Pending | CodeSweepProgress::Complete
            ));
        }
        assert_eq!(remaining, 0);
        assert_eq!(Arc::strong_count(&marker), 1);
        // The fixture moved its one span into the retired locations.
        assert_eq!(source.strong_count(), source_refs - 1);
        assert_eq!(vm.call_value(&survivor, &[]).unwrap().values, ["42"]);
    }

    #[test]
    fn code_publication_invalidates_paused_sweep_for_reuse_and_append() {
        for append in [false, true] {
            let mut vm = Vm::default();
            let start = vm.functions.len();
            vm.insert_code(start, vec![Function::default(); 256]);
            vm.free_functions.prepare(vm.functions.len()).unwrap();
            vm.free_functions.release(start);
            let mut live = vec![true; vm.functions.len()];
            live[start] = false;
            vm.begin_code_sweep(live).unwrap();
            assert_eq!(
                vm.advance_code_sweep(None).unwrap(),
                CodeSweepProgress::Pending
            );
            let slot = if append { vm.functions.len() } else { start };
            let len = vm.functions.len();
            vm.insert_code(
                slot,
                vec![Function {
                    code: vec![Op::Return].into(),
                    ..Default::default()
                }],
            );
            assert_eq!(vm.functions.len(), len + usize::from(append));
            let before = (
                vm.functions.len(),
                vm.free_functions.count,
                vm.installed_instructions,
            );
            assert_eq!(
                vm.advance_code_sweep(None).unwrap(),
                CodeSweepProgress::Invalidated
            );
            assert_eq!(
                vm.advance_code_sweep(None).unwrap_err().kind,
                ErrorKind::State
            );
            assert_eq!(
                before,
                (
                    vm.functions.len(),
                    vm.free_functions.count,
                    vm.installed_instructions
                )
            );
            vm.sweep_code(vec![true; vm.functions.len()], None).unwrap();
            assert_eq!(vm.functions[slot].code.len(), 1);
            assert!(!vm.free_functions.contains(slot));
        }
    }

    #[test]
    fn sliced_sweep_cancellation_poisoning_keeps_detached_payload_until_fresh_attempt() {
        use triomphe::Arc;
        let mut vm = Vm::default();
        let marker = Arc::new(Vec::new());
        let slot = vm.functions.len();
        vm.insert_code(
            slot,
            vec![Function {
                code: vec![
                    Op::BindValues {
                        function: 0,
                        groups: marker.clone(),
                        tail: false
                    };
                    1024
                ]
                .into(),
                ..Default::default()
            }],
        );
        let mut live = vec![true; vm.functions.len()];
        live[slot] = false;
        vm.begin_code_sweep(live).unwrap();
        assert_eq!(
            vm.advance_code_sweep(None).unwrap(),
            CodeSweepProgress::Pending
        );
        let count = Arc::strong_count(&marker);
        let cancellation = crate::Cancellation::after_polls(1).0;
        assert_eq!(
            vm.advance_code_sweep(Some(&cancellation)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(
            vm.advance_code_sweep(None).unwrap_err().kind,
            ErrorKind::State
        );
        assert_eq!(Arc::strong_count(&marker), count);
        // Starting an invalid mark plan must not destroy an earlier payload.
        assert_eq!(
            vm.begin_code_sweep(Vec::new()).unwrap_err().kind,
            ErrorKind::State
        );
        assert_eq!(Arc::strong_count(&marker), count);
        vm.insert_code(
            slot,
            vec![Function {
                code: vec![Op::Return].into(),
                ..Default::default()
            }],
        );
        vm.sweep_code(vec![true; vm.functions.len()], None).unwrap();
        assert_eq!(Arc::strong_count(&marker), 1);
        assert_eq!(vm.functions[slot].code.len(), 1);
        assert!(vm.retiring_function.as_deref().is_none_or(Option::is_none));
    }

    #[test]
    fn cancelled_initializer_root_scan_preserves_heap_and_callable_code() {
        let mut vm = Vm::default();
        let handle = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
        let procedure = vm.roots.get(&handle).unwrap();
        vm.eval("0").unwrap();
        drop(handle);
        let mut chain = procedure.clone();
        let mut graph = Vec::with_capacity(32768);
        let start = vm
            .control
            .library_initializers
            .keys()
            .next_back()
            .map_or(0, |id| id + 1);
        for offset in 0..32768 {
            chain = vm
                .heap
                .alloc(Object::Pair(Value::Nil, chain, false))
                .unwrap();
            graph.push(chain.clone());
            vm.control
                .library_initializers
                .insert(start + offset, chain.clone());
        }
        let garbage = vm
            .heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let before = (
            vm.heap.live,
            vm.heap.bytes,
            vm.heap.collections,
            vm.installed_instructions,
        );
        let token = crate::Cancellation::after_polls(12).0;
        let error = vm.collect_with_cancellation(Some(&token)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(
            before,
            (
                vm.heap.live,
                vm.heap.bytes,
                vm.heap.collections,
                vm.installed_instructions
            )
        );
        assert!(vm.heap.get(&garbage).is_ok());
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&garbage).is_err());
        let mut previous = &procedure;
        for node in &graph {
            assert!(
                matches!(vm.heap.get(node).unwrap(), Object::Pair(Value::Nil, next, false) if next == previous)
            );
            previous = node;
        }
        let handle = vm.roots.keep(procedure).unwrap();
        assert_eq!(vm.call_value(&handle, &[]).unwrap().values, ["42"]);
    }

    #[test]
    fn large_dead_function_releases_operands_in_cancellable_batches() {
        use triomphe::Arc;
        for interior in [false, true] {
            let mut vm = Vm::default();
            let survivor = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
            let marker = Arc::new(Vec::new());
            let op = Op::BindValues {
                function: 0,
                groups: marker.clone(),
                tail: false,
            };
            let function = Function {
                code: vec![op; 4096].into(),
                ..Default::default()
            };
            let slot = vm.functions.len();
            let prior = vm.installed_instructions;
            vm.insert_code(slot, vec![function]);
            if interior {
                vm.insert_code(slot + 1, vec![Function::default()]);
            }
            vm.free_functions.prepare(vm.functions.len()).unwrap();
            let mut live = vec![true; vm.functions.len()];
            live[slot] = false;
            let token = crate::Cancellation::after_polls(2).0;
            assert_eq!(
                vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            assert_eq!(
                Arc::strong_count(&marker),
                1 + 4096 - 64,
                "unreleased operands"
            );
            assert_eq!(vm.installed_instructions, prior);
            assert_eq!(vm.stats.code_instructions, prior);
            assert_eq!(vm.stats.code_slots, vm.functions.len());
            assert_eq!(
                vm.stats.code_functions,
                vm.functions.len() - vm.free_functions.count
            );
            assert_eq!(vm.free_functions.contains(slot), interior);
            vm.insert_code(
                slot,
                vec![Function {
                    code: vec![Op::Return].into(),
                    ..Default::default()
                }],
            );
            let retry_live = vec![true; vm.functions.len()];
            assert_eq!(
                vm.sweep_code(retry_live.clone(), Some(&token))
                    .unwrap_err()
                    .kind,
                ErrorKind::Cancelled
            );
            assert_eq!(Arc::strong_count(&marker), 1 + 4096 - 64);
            vm.try_collect_garbage().unwrap();
            assert_eq!(Arc::strong_count(&marker), 1);
            assert_eq!(vm.call_value(&survivor, &[]).unwrap().values, ["42"]);
        }
    }

    #[test]
    fn retirement_budget_spans_fields_and_short_functions() {
        let mut vm = Vm::default();
        let span = crate::SourceText::new("retire.ss", "x").span(0, 1);
        let identity = span.source.clone().unwrap();
        let before = identity.strong_count();
        let base = vm.functions.len();
        let end = base.next_multiple_of(64) + 64;
        vm.insert_code(base, vec![Function::default(); end - base - 2]);
        for _ in 0..2 {
            let slot = vm.functions.len();
            vm.insert_code(
                slot,
                vec![Function {
                    code: vec![Op::Return; 30].into(),
                    locations: vec![Some(span.clone()); 25],
                    ..Default::default()
                }],
            );
        }
        vm.free_functions.prepare(end).unwrap();
        let mut live = vec![true; end];
        live[end - 2..].fill(false);
        let token = crate::Cancellation::after_polls(2).0;
        assert_eq!(
            vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        let pending = vm.retiring_function.as_deref().and_then(Option::as_ref).unwrap();
        assert_eq!(pending.code.len(), 21);
        assert_eq!(identity.strong_count(), before + 25);
        live.truncate(vm.functions.len());
        vm.sweep_code(live.clone(), None).unwrap();
        assert_eq!(identity.strong_count(), before);
    }

    #[test]
    fn shared_instruction_owner_survives_interrupted_metadata_retirement() {
        use triomphe::Arc;
        let mut vm = Vm::default();
        let marker = Arc::new(Vec::new());
        let operations = crate::compiler::Instructions::from(vec![
            Op::BindValues {
                function: 0,
                groups: marker.clone(),
                tail: false
            };
            1024
        ]);
        let span = crate::SourceText::new("retire.ss", "x").span(0, 1);
        let identity = span.source.clone().unwrap();
        let baseline = identity.strong_count();
        let slots = vm.functions.len();
        vm.insert_code(
            slots,
            vec![
                Function {
                    code: operations.clone(),
                    ..Default::default()
                },
                Function {
                    code: operations,
                    locations: vec![Some(span.clone()); 1024],
                    params: vec![String::from("x"); 256],
                    locals: (0..256)
                        .map(|i| (format!("x{i}"), String::from("x")))
                        .collect(),
                    ..Default::default()
                },
            ],
        );
        vm.free_functions.prepare(vm.functions.len()).unwrap();
        let mut live = vec![true; vm.functions.len()];
        live[slots + 1] = false;
        let token = crate::Cancellation::after_polls(2).0;
        assert_eq!(
            vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(Arc::strong_count(&marker), 1025);
        assert_eq!(identity.strong_count(), baseline + 960);
        live.pop();
        let token = crate::Cancellation::after_polls(17).0;
        assert_eq!(
            vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        let pending = vm.retiring_function.as_deref().and_then(Option::as_ref).unwrap();
        assert_eq!(
            (
                pending.locations.len(),
                pending.params.len(),
                pending.locals.len()
            ),
            (0, 192, 256)
        );
        let token = crate::Cancellation::after_polls(5).0;
        assert_eq!(
            vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        let pending = vm.retiring_function.as_deref().and_then(Option::as_ref).unwrap();
        assert_eq!((pending.params.len(), pending.locals.len()), (0, 192));
        vm.sweep_code(live.clone(), None).unwrap();
        assert_eq!(identity.strong_count(), baseline);
        assert_eq!(vm.functions[slots].code.len(), 1024);
        live[slots] = false;
        vm.sweep_code(live.clone(), None).unwrap();
        assert_eq!(Arc::strong_count(&marker), 1);
    }

    #[test]
    fn transformer_install_preserves_transitive_backward_and_forward_references() {
        let mut vm = Vm::default();
        let function = |ops: Vec<Op>| Function {
            code: ops.into(),
            ..Default::default()
        };
        let program = [
            function(vec![Op::Return; 1024]),
            function(vec![Op::Closure(4), Op::Return]),
            function(vec![Op::Closure(1), Op::Return]),
            function(vec![Op::Closure(2), Op::Return]),
            function(vec![Op::Return]),
        ];
        let installed = vm.installed_instructions;
        let entry = vm
            .install_compiler_entry(&program, &BTreeMap::new(), 3)
            .unwrap();
        assert_eq!(vm.installed_instructions - installed, 7);
        assert!(matches!(vm.functions[entry].code[0], Op::Closure(id) if id == entry - 1));
        assert!(matches!(vm.functions[entry-1].code[0], Op::Closure(id) if id == entry - 2));
        assert!(matches!(vm.functions[entry-2].code[0], Op::Closure(id) if id == entry + 1));
    }

    #[test]
    fn transformer_install_includes_missing_initializers_and_reuses_installed_ones() {
        let mut vm = Vm::default();
        let function = |n| Function {
            code: vec![Op::Return; n].into(),
            ..Default::default()
        };
        let program = [function(1024), function(2), function(3), function(4)];
        let libraries = BTreeMap::from([(usize::MAX, 1)]);
        let installed = vm.installed_instructions;
        let entry = vm.install_compiler_entry(&program, &libraries, 3).unwrap();
        let initializer = vm.control.library_initializers[&usize::MAX].clone();
        assert!(
            matches!(vm.heap.get(&initializer).unwrap(), Object::Closure {function,..} if *function == entry-2)
        );
        assert_eq!(vm.installed_instructions - installed, 9);
        vm.install_compiler_entry(&program, &libraries, 3).unwrap();
        assert_eq!(vm.installed_instructions - installed, 13);
        assert_eq!(vm.control.library_initializers[&usize::MAX], initializer);
    }

    #[test]
    fn instruction_count_tracks_admission_holes_reuse_and_empty_sweep() {
        let mut vm = Vm::default();
        let oracle = |vm: &Vm| vm.functions.iter().map(|f| f.code.len()).sum::<usize>();
        assert_eq!(vm.installed_instructions, oracle(&vm));
        let initial = vm.installed_instructions;
        let initial_slots = vm.functions.len();
        let new = |n| Function {
            code: vec![Op::Return; n].into(),
            ..Default::default()
        };
        let empty = BTreeMap::new();
        vm.free_functions = FreeCodeSlots::default();
        let base = vm
            .install_compiler_code(&[new(3), new(5), new(7), new(2)], &empty)
            .unwrap();
        assert_eq!(base, initial_slots);
        assert_eq!(vm.installed_instructions, initial + 17);
        let mut live = vec![true; vm.functions.len()];
        live[base + 1] = false;
        live[base + 3] = false;
        vm.free_functions.prepare(live.len()).unwrap();
        vm.sweep_code(live.clone(), None).unwrap();
        assert_eq!(vm.free_functions.count, 1);
        assert!(vm.free_functions.contains(base + 1));
        assert_eq!(vm.functions.len(), base + 3);
        assert_eq!(vm.installed_instructions, initial + 10);
        vm.limits.code_instructions = initial + 14;
        let error = vm.install_compiler_code(&[new(5)], &empty).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(vm.code_base(1).unwrap(), base + 1);
        assert_eq!(
            vm.install_compiler_code(&[new(4)], &empty).unwrap(),
            base + 1
        );
        assert_eq!(vm.free_functions.count, 0);
        assert_eq!(vm.installed_instructions, oracle(&vm));
        assert_eq!(vm.installed_instructions, vm.limits.code_instructions);
        vm.sweep_code(vec![false; vm.functions.len()], None)
            .unwrap();
        assert_eq!(vm.free_functions.count, 0);
        assert!(vm.functions.is_empty());
        assert_eq!(vm.installed_instructions, 0);
        assert_eq!(vm.stats.code_instructions, 0);
    }

    #[test]
    fn fragmented_code_search_stops_before_a_late_fit_when_cancelled() {
        let mut vm = Vm::default();
        let base = vm.functions.len();
        vm.functions.resize_with(base + 8195, Function::default);
        vm.free_functions = FreeCodeSlots::default();
        vm.free_functions.prepare(vm.functions.len()).unwrap();
        for slot in (base..base + 8192)
            .step_by(2)
            .chain(base + 8192..base + 8195)
        {
            vm.free_functions.release(slot);
        }
        let free = vm.free_functions.clone();
        let (token, polls) = crate::Cancellation::after_polls(3);
        vm.set_cancellation(token).unwrap();
        assert_eq!(vm.code_base(3).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(
            vm.cancellation.is_cancelled(),
            "scanned {} slots without reaching the cancellation check",
            free.count
        );
        assert_eq!(polls.0.load(core::sync::atomic::Ordering::SeqCst), 3);
        assert_eq!(vm.free_functions, free);
        vm.set_cancellation(crate::Cancellation::default()).unwrap();
        assert_eq!(vm.code_base(3).unwrap(), base + 8192);
        assert_eq!(vm.code_base(4).unwrap(), base + 8195);
    }

    fn churn(vm: &mut Vm, count: usize) {
        for i in 0..count {
            assert_eq!(
                vm.eval_named("replacement.ss", &format!("((lambda (x) (+ x 1)) {i})"))
                    .unwrap()
                    .values,
                vec![format!("{}", i + 1)],
            );
        }
        vm.collect_garbage();
    }

    #[test]
    fn interrupted_code_retirement_keeps_partial_index_counts_and_old_closure() {
        let mut vm = Vm::default();
        let closure = vm
            .eval("(let ((x 40)) (lambda () (+ x 2)))")
            .unwrap()
            .objects
            .remove(0);
        let base = vm.functions.len();
        let end = base.next_multiple_of(64) + 256;
        let body = Function {
            code: vec![Op::Return].into(),
            ..Default::default()
        };
        vm.insert_code(base, vec![body.clone(); end - base]);
        vm.free_functions.prepare(end).unwrap();
        let mut live = vec![true; end];
        // One old hole outside the block that will be visited before cancellation.
        live[base + 1] = false;
        vm.sweep_code(live.clone(), None).unwrap();
        let before = vm.installed_instructions;
        live[base..].fill(false);
        live[end - 10] = true;
        let token = crate::Cancellation::after_polls(2).0;
        assert_eq!(
            vm.sweep_code(live.clone(), Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(vm.functions.len(), end - 9);
        assert_eq!(vm.installed_instructions, before - 63);
        assert!(vm.free_functions.contains(base + 1));
        assert!(!vm.free_functions.contains(end - 65));
        assert!(!vm.free_functions.contains(end - 10));
        assert!(!vm.free_functions.contains(end - 1));
        assert_eq!(vm.code_base(50).unwrap(), end - 64);
        assert_eq!(
            vm.stats.code_functions,
            vm.functions.len() - vm.free_functions.count
        );
        assert_eq!(
            vm.stats.code_instructions,
            vm.functions.iter().map(|f| f.code.len()).sum::<usize>()
        );
        let dst = vm
            .install_compiler_code(&vec![body; 50], &BTreeMap::new())
            .unwrap();
        assert_eq!(dst, end - 64);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.call_value(&closure, &[]).unwrap().values, ["42"]);
    }

    #[test]
    fn consecutive_code_holes_across_word_boundary_preserve_first_fit() {
        let mut vm = Vm::default();
        let base = vm.functions.len();
        let boundary = base.next_multiple_of(64) + 64;
        let end = boundary + 70;
        vm.insert_code(base, vec![Function::default(); end - base]);
        vm.free_functions.prepare(end).unwrap();
        let mut live = vec![true; end];
        live[boundary - 2..boundary + 2].fill(false);
        live[boundary + 60..end - 1].fill(false);
        vm.sweep_code(live.clone(), None).unwrap();
        assert_eq!(vm.code_base(4).unwrap(), boundary - 2);
        assert_eq!(vm.code_base(5).unwrap(), boundary + 60);
        vm.insert_code(boundary - 2, vec![Function::default(); 3]);
        assert_eq!(vm.code_base(4).unwrap(), boundary + 60);
    }

    #[test]
    fn interrupted_operand_scan_preserves_heap_and_callable_code_on_retry() {
        let mut vm = Vm::default();
        let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
        let value = vm.roots.get(&saved).unwrap();
        vm.control.frames.push(Frame::Preserve(vec![value; 8192]));
        let before = (
            vm.heap.live,
            vm.heap.bytes,
            vm.heap.collections,
            vm.free_functions.clone(),
        );
        let token = crate::Cancellation::after_polls(4).0;
        let error = vm.collect_with_cancellation(Some(&token)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(
            (
                vm.heap.live,
                vm.heap.bytes,
                vm.heap.collections,
                vm.free_functions.clone()
            ),
            before
        );
        assert!(matches!(vm.control.frames.pop(), Some(Frame::Preserve(v)) if v.len()==8192));
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
    }

    #[test]
    fn automatic_marking_observes_cancellation_before_the_next_instruction() {
        let mut vm = Vm::default();
        let root = vm.eval("(make-vector 8192 42)").unwrap().objects.remove(0);
        vm.start("(+ 20 22)").unwrap();
        vm.since_gc = vm.limits.gc_interval;
        vm.cancellation = crate::Cancellation::after_polls(12).0;
        let instructions = vm.stats.instructions;
        let error = loop {
            match vm.run_slice(1) {
                Ok(crate::RunState::Yielded) => {
                    assert_eq!(vm.stats.instructions, instructions);
                }
                Ok(_) => panic!("automatic GC ran the next instruction before cancellation"),
                Err(error) => break error,
            }
        };
        assert_eq!(vm.stats.instructions, instructions);
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert!(!vm.is_running());
        vm.set_cancellation(crate::Cancellation::default()).unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.export_value(&root).unwrap(),
            crate::Datum::Vector(vec![crate::Datum::Number(crate::Number::integer(42)); 8192])
        );
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    #[test]
    fn repeated_compilation_reclaims_instructions_and_reuses_slots() {
        let mut vm = Vm::default();
        let slots = vm.functions.len();
        let instructions: usize = vm.functions.iter().map(|f| f.code.len()).sum();
        vm.limits.code_instructions = instructions + 256;
        churn(&mut vm, 1024);
        assert!(
            vm.stats.code_slots <= slots + 16,
            "{} -> {}",
            slots,
            vm.stats.code_slots
        );
        assert!(vm.stats.code_instructions <= instructions + 128);
        let after = vm.stats.code_slots;
        churn(&mut vm, 1024);
        assert!(vm.stats.code_slots <= after + 4);
    }

    #[test]
    fn rooted_old_closure_and_its_uncreated_children_survive_slot_reuse() {
        let mut vm = Vm::default();
        let factory = vm
            .eval_named(
                "factory.ss",
                "(let ((n 40)) (lambda () (lambda () (+ n 2))))",
            )
            .unwrap()
            .objects
            .remove(0);
        churn(&mut vm, 128);
        let child = vm.call_value(&factory, &[]).unwrap().objects.remove(0);
        drop(factory);
        churn(&mut vm, 128);
        assert_eq!(vm.call_value(&child, &[]).unwrap().values, ["42"]);
        drop(child);
        churn(&mut vm, 2);
        assert!(
            vm.functions
                .iter()
                .flat_map(|f| &f.locations)
                .flatten()
                .all(|span| span.name != "factory.ss")
        );
    }

    #[test]
    fn host_rooted_multishot_continuation_preserves_old_code_and_locations() {
        let mut vm = Vm::default();
        let continuation = vm
            .eval_named("saved-continuation.ss", "(call/cc (lambda (k) k))")
            .unwrap()
            .objects
            .remove(0);
        churn(&mut vm, 128);
        for expected in [7, 9] {
            let argument = vm
                .import_value(&Datum::Number(Number::integer(expected)), false)
                .unwrap();
            assert_eq!(
                vm.call_value(&continuation, &[argument]).unwrap().values,
                [format!("{expected}")]
            );
        }
        let old = vm
            .eval_named("old-error.ss", "(lambda () (car 1))")
            .unwrap()
            .objects
            .remove(0);
        churn(&mut vm, 128);
        assert_eq!(
            vm.call_value(&old, &[]).unwrap_err().span.unwrap().name,
            "old-error.ss"
        );
    }

    #[test]
    fn retained_templates_and_closures_are_traced_to_a_joint_fixed_point() {
        use crate::syntax::{Context, Plan, Template, Wrapped};
        let mut vm = Vm::default();
        let base = vm.functions.len();
        let object = vm
            .heap
            .alloc(Object::Pair(Value::Boolean(true), Value::Nil, false))
            .unwrap();
        let closure = vm
            .heap
            .alloc(Object::Closure {
                function: base + 1,
                env: vm.global.clone(),
            })
            .unwrap();
        let make = |value| Function {
            code: vec![
                Op::SyntaxPlan(Box::new(Plan::Template(Template::Constant(Box::new(
                    Wrapped {
                        datum: (compiler::Datum::Embedded(value)).into(),
                        context: triomphe::Arc::new(Context::default()),
                    },
                ))))),
                Op::Return,
            ]
            .into(),
            ..Default::default()
        };
        vm.insert_code(base, vec![make(closure), make(object.clone())]);
        vm.control.last_code = Some(base);
        vm.collect_garbage();
        assert!(matches!(vm.heap.get(&object), Ok(Object::Pair(..))));
        assert!(!vm.free_functions.contains(base + 1));
        vm.control.last_code = None;
        vm.collect_garbage();
        assert!(vm.heap.get(&object).is_err());
        assert!(vm.functions.len() <= base);
    }

    #[test]
    fn compiler_install_checks_owned_metadata_before_publishing() {
        let long = "v".repeat(4096);
        let functions = [
            Function {
                name: long.clone(),
                ..Default::default()
            },
            Function {
                params: vec![long.clone()],
                ..Default::default()
            },
            Function {
                rest: Some(long.clone()),
                ..Default::default()
            },
            Function {
                locals: crate::name_table::NameTable::from([("x".into(), long)]),
                ..Default::default()
            },
            Function {
                locations: vec![None; 1024],
                ..Default::default()
            },
            Function {
                lexical_depths: vec![None; 1024],
                ..Default::default()
            },
        ];
        let mut accepted = Vec::new();
        for (index, function) in functions.into_iter().enumerate() {
            let mut vm = Vm::default();
            let start = vm.functions.len();
            set_install_limits(&mut vm, 2048, 1_000_000);
            match vm.install_compiler_code(core::slice::from_ref(&function), &BTreeMap::new()) {
                Ok(_) => accepted.push(index),
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::Resource);
                    assert_eq!(start, vm.functions.len());
                }
            }
        }
        assert!(accepted.is_empty(), "metadata accepted: {accepted:?}");
    }

    #[test]
    fn compiler_install_charges_detached_instruction_payloads() {
        let code = [
            Op::Load("v".repeat(4096)),
            Op::CaseMatch(vec![Datum::String("x".repeat(4096))]),
            Op::Constant(Datum::Bytevector(vec![0; 4096])),
            Op::SyntaxPlan(Box::new(crate::syntax::Plan::Pattern {
                pattern: crate::syntax::Pattern::Any,
                variables: vec!["p".repeat(4096)],
            })),
        ];
        let mut accepted = Vec::new();
        for (index, op) in code.into_iter().enumerate() {
            let mut vm = Vm::default();
            let start = vm.functions.len();
            let function = Function {
                code: vec![op, Op::Closure(0), Op::Return].into(),
                ..Default::default()
            };
            let functions = [function, Function::default()];
            assert_ne!(vm.code_base(functions.len()).unwrap(), 0);
            set_install_limits(&mut vm, 2048, 1_000_000);
            match vm.install_compiler_code(&functions, &BTreeMap::new()) {
                Ok(_) => accepted.push(index),
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::Resource);
                    assert_eq!(start, vm.functions.len());
                    assert!(matches!(&functions[0].code[1], Op::Closure(0)));
                }
            }
        }
        assert!(
            accepted.is_empty(),
            "instruction payloads accepted: {accepted:?}"
        );
    }

    fn set_install_limits(vm: &mut Vm, allocation_bytes: u64, work_units: u64) {
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes,
                work_units,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap(),
        ));
    }

    #[test]
    fn relocation_scan_accounts_for_long_shared_and_owned_code() {
        let vm = &mut Vm::default();
        for closure_at in [None, Some(0), Some(127), Some(4095)] {
            for shared in [false, true] {
                let mut ops = vec![Op::Return; 4096];
                if let Some(index) = closure_at {
                    ops[index] = Op::Closure(7);
                }
                let mut function = Function {
                    code: ops.into(),
                    ..Default::default()
                };
                let original = shared.then(|| function.code.clone());
                set_install_limits(vm, 1_000_000, 32);
                let result = vm.relocate_functions(core::slice::from_mut(&mut function), 3, 1, 0);
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                if let (Some(code), Some(index)) = (&original, closure_at) {
                    assert!(matches!(code[index], Op::Closure(7)));
                }
            }
        }
    }

    #[test]
    fn relocation_scan_recognizes_late_addresses_and_stops_on_cancellation() {
        let mut vm = Vm::default();
        let mut ops = vec![Op::Return; 257];
        ops[193] = Op::Closure(4);
        let mut function = Function {
            code: ops.into(),
            ..Default::default()
        };
        let original = function.code.clone();
        vm.cancelled = true;
        assert_eq!(
            vm.relocate_functions(core::slice::from_mut(&mut function), 0, 1, 0)
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        vm.cancelled = false;
        vm.relocate_functions(core::slice::from_mut(&mut function), 0, 1, 0)
            .unwrap();
        assert_eq!(original.as_ptr(), function.code.as_ptr());
        vm.relocate_functions(core::slice::from_mut(&mut function), 3, 2, 0)
            .unwrap();
        assert!(matches!(original[193], Op::Closure(4)));
        assert!(matches!(function.code[193], Op::Closure(7)));
    }

    #[test]
    fn cancelled_submission_restarts_only_with_a_live_token() {
        for interactive in [false, true] {
            let mut vm = Vm::default();
            if interactive {
                vm.enable_interaction().unwrap();
            }
            vm.start("42").unwrap();
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            let token = crate::Cancellation::default();
            vm.set_cancellation(token.clone()).unwrap();
            vm.start("43").unwrap();
            token.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(vm.eval("43").unwrap_err().kind, ErrorKind::Cancelled);
            vm.set_cancellation(crate::Cancellation::default()).unwrap();
            assert_eq!(vm.eval("43").unwrap().values, ["43"]);
        }
    }

    #[test]
    fn fallback_library_closure_can_retry_after_heap_refusal() {
        let mut vm = Vm::default();
        let library = usize::MAX;
        let live = vm.heap.live;
        let frames = vm.control.frames.len();
        let limit = vm.heap.set_test_object_limit(live);
        assert_eq!(
            vm.invoke_library(library, Some(0)).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(vm.heap.live, live);
        assert_eq!(vm.control.frames.len(), frames);
        assert!(vm.control.pending.is_none());
        assert!(!vm.library_states.contains_key(&library));

        vm.heap.set_test_object_limit(limit);
        assert!(vm.invoke_library(library, Some(0)).unwrap());
        let (procedure, args) = vm.control.pending.as_ref().unwrap();
        assert!(args.is_empty());
        assert!(
            matches!(vm.heap.get(procedure), Ok(Object::Closure { function: 0, env }) if *env == vm.global)
        );
        assert_eq!(vm.library_states.get(&library), Some(&false));
        vm.complete_library_initialization(library).unwrap();
        assert!(!vm.invoke_library(library, Some(0)).unwrap());
    }

    #[test]
    fn library_admission_frame_failure_allows_retry_before_initializer_runs() {
        let mut vm = Vm::default();
        let library = usize::MAX;
        vm.install_library_initializers(&BTreeMap::from([(library, 0)]), 0, 0)
            .unwrap();
        let frames = vm.control.frames.len();
        let limit = vm.limits.frames;
        vm.limits.frames = frames;
        assert_eq!(
            vm.invoke_library(library, None).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(vm.control.frames.len(), frames);
        assert!(vm.control.pending.is_none());
        assert!(
            !vm.library_states.contains_key(&library),
            "library marked before frame admission"
        );
        vm.limits.frames = limit;
        assert!(vm.invoke_library(library, None).unwrap());
        assert!(
            matches!(vm.control.frames.last(), Some(Frame::LibraryInitialized(id)) if *id == library)
        );
        assert!(vm.control.pending.is_some());
        assert_eq!(
            vm.invoke_library(library, None).unwrap_err().kind,
            ErrorKind::Assertion
        );
    }

    #[test]
    fn library_admission_keeps_old_entries_and_discards_partial_batches() {
        let mut vm = Vm::default();
        let first = usize::MAX - 2;
        vm.install_library_initializers(&BTreeMap::from([(first, 0)]), 0, 0)
            .unwrap();
        let original = vm.control.library_initializers[&first].clone();
        let count = vm.control.library_initializers.len();
        let items = BTreeMap::from([(first, 0), (first + 1, 0), (first + 2, 0)]);
        let mut errors = 0;
        for allowance in (1..=513).step_by(16) {
            set_install_limits(&mut vm, allowance, 1_000_000);
            match vm.install_library_initializers(&items, 0, 0) {
                Ok(()) => break,
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::Resource);
                    assert_eq!(
                        vm.control.library_initializers.len(),
                        count,
                        "partial batch at {allowance}"
                    );
                    errors += 1;
                }
            }
        }
        assert!(errors > 1);
        assert_eq!(vm.control.library_initializers.len(), count + 2);
        assert!(
            matches!((&vm.control.library_initializers[&first], original),
            (Value::Object(current), Value::Object(old)) if *current == old)
        );
    }

    #[test]
    fn dropping_or_cancelling_partial_publication_rolls_back_slots_and_libraries() {
        use core::{
            future::Future,
            pin::pin,
            task::{Context, Waker},
        };
        fn code() -> Vec<Function> {
            (1..=3)
                .map(|n| Function {
                    code: vec![Op::Return; n].into(),
                    ..Default::default()
                })
                .collect()
        }
        for reuse in [false, true] {
            for cancel in [false, true] {
                for stop_after in 1..5 {
                    let mut vm = Vm::default();
                    let base = vm.functions.len();
                    if reuse {
                        vm.functions.resize_with(base + 3, Function::default);
                        vm.free_functions.prepare(base + 3).unwrap();
                        for i in base..base + 3 {
                            vm.free_functions.release(i);
                        }
                    }
                    let len = vm.functions.len();
                    let instructions = vm.installed_instructions;
                    let free = vm.free_functions.clone();
                    let initializers = vm.control.library_initializers.clone();
                    let token = crate::Cancellation::default();
                    vm.set_cancellation(token.clone()).unwrap();
                    let ids = [usize::MAX - 1, usize::MAX];
                    let incoming = || vec![(ids[0], Value::Nil), (ids[1], Value::Nil)];
                    {
                        let mut slice = compiler::CompileSlice::new(NonZeroUsize::MIN);
                        let mut future =
                            pin!(vm.publish_code_sliced(base, code(), incoming(), &mut slice));
                        let mut context = Context::from_waker(Waker::noop());
                        for _ in 0..stop_after {
                            assert!(future.as_mut().poll(&mut context).is_pending());
                        }
                        if cancel {
                            token.cancel();
                            assert!(
                                matches!(future.as_mut().poll(&mut context), core::task::Poll::Ready(Err(e)) if e.kind==ErrorKind::Cancelled)
                            );
                        }
                    }
                    assert_eq!(vm.functions.len(), len);
                    assert_eq!(vm.installed_instructions, instructions);
                    assert_eq!(vm.free_functions, free);
                    assert_eq!(vm.control.library_initializers, initializers);
                    vm.set_cancellation(crate::Cancellation::default()).unwrap();
                    assert_eq!(vm.code_base(3).unwrap(), base);
                    let mut slice = compiler::CompileSlice::new(NonZeroUsize::MIN);
                    crate::arithmetic_slice::finish(vm.publish_code_sliced(
                        base,
                        code(),
                        incoming(),
                        &mut slice,
                    ))
                    .unwrap();
                    assert_eq!(vm.installed_instructions, instructions + 6);
                    assert_eq!(
                        vm.functions[base..base + 3]
                            .iter()
                            .map(|f| f.code.len())
                            .collect::<Vec<_>>(),
                        [1, 2, 3]
                    );
                    assert!(
                        ids.iter()
                            .all(|id| vm.control.library_initializers.contains_key(id))
                    );
                }
            }
        }
    }

    #[test]
    fn library_admission_failed_program_does_not_publish_code_or_debug_units() {
        let mut vm = Vm::default();
        let program = || {
            let mut expansion = compiler::Expansion::default();
            let mut program =
                compiler::compile_libraries(&Limits::default(), &[], &mut expansion, &[]).unwrap();
            program.initializers.insert(usize::MAX, 0);
            program
        };
        let previous = (vm.functions.len(), vm.control.last_code, vm.debugger.units);
        set_install_limits(&mut vm, 1, 1_000_000);
        assert_eq!(
            vm.retain_program(program(), true).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(
            (vm.functions.len(), vm.control.last_code, vm.debugger.units),
            previous,
            "code published before library admission"
        );
        assert!(!vm.control.library_initializers.contains_key(&usize::MAX));
        vm.attach_budget(None);
        let base = vm.retain_program(program(), true).unwrap();
        assert!(
            matches!(vm.heap.get(&vm.control.library_initializers[&usize::MAX]), Ok(Object::Closure { function, .. }) if *function == base)
        );
    }

    #[test]
    fn compiler_install_shares_position_independent_code_and_relocates_references() {
        let mut vm = Vm::default();
        let literal = Function {
            code: vec![Op::Constant(Datum::String("x".repeat(16_381))), Op::Return].into(),
            ..Default::default()
        };
        let references = Function {
            code: vec![
                Op::Closure(0),
                Op::InvokeLibrary {
                    library: 0,
                    function: Some(0),
                },
                Op::Return,
            ]
            .into(),
            ..Default::default()
        };
        let original = [literal, references];
        let base = vm
            .install_compiler_code(&original, &BTreeMap::new())
            .unwrap();
        assert_ne!(base, 0);
        assert_eq!(vm.functions[base].code.as_ptr(), original[0].code.as_ptr());
        assert!(matches!(&vm.functions[base + 1].code[..],
            [Op::Closure(a), Op::InvokeLibrary { function: Some(b), .. }, Op::Return] if *a == base && *b == base));
        assert!(matches!(
            &original[1].code[..],
            [
                Op::Closure(0),
                Op::InvokeLibrary {
                    function: Some(0),
                    ..
                },
                Op::Return
            ]
        ));
    }

    #[test]
    fn reused_code_slots_never_reuse_hygiene_epochs() {
        use crate::syntax::{Context, Plan, Template, Wrapped};
        let mut vm = Vm::default();
        let function = Function {
            code: vec![
                Op::SyntaxPlan(Box::new(Plan::Template(Template::Constant(Box::new(
                    Wrapped {
                        datum: (compiler::Datum::Symbol("x".into(), None)).into(),
                        context: triomphe::Arc::new(Context::default()),
                    },
                ))))),
                Op::Return,
            ]
            .into(),
            ..Default::default()
        };
        let mut previous = None;
        let mut old_slot = None;
        for _ in 0..64 {
            let base = vm
                .install_compiler_code(core::slice::from_ref(&function), &BTreeMap::new())
                .unwrap();
            if let Some(old) = old_slot {
                assert_eq!(base, old);
            }
            old_slot = Some(base);
            let Op::SyntaxPlan(plan) = &vm.functions[base].code[0] else {
                panic!("missing plan")
            };
            let Plan::Template(Template::Constant(wrapped)) = &**plan else {
                panic!("missing template")
            };
            if let Some(old) = previous {
                assert!(wrapped.context.epoch > old);
            }
            previous = Some(wrapped.context.epoch);
            vm.collect_garbage();
        }
    }

    #[test]
    fn eval_loop_can_reclaim_code_while_outer_program_is_running() {
        let mut vm = Vm::default();
        let baseline: usize = vm.functions.iter().map(|f| f.code.len()).sum();
        vm.limits.code_instructions = baseline + 1024;
        vm.limits.gc_interval = 1;
        assert_eq!(vm.eval("(import (rnrs) (rnrs eval)) (define e (environment '(rnrs))) (let loop ((n 500)) (if (= n 0) 42 (begin (eval '(+ 1 2) e) (loop (- n 1)))))")
            .unwrap().values, ["42"]);
        assert!(vm.stats.code_instructions <= baseline + 512);
    }

    #[test]
    fn failed_interaction_keeps_inspectable_locals_until_submit_or_drop() {
        use alloc::sync::Arc;
        for submit in [true, false] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define probe #f)").unwrap();
            let payload = Arc::new(());
            let weak = Arc::downgrade(&payload);
            let reference = crate::HostType::new("diagnostic")
                .unwrap()
                .wrap(payload)
                .unwrap();
            let object = vm.heap.alloc(Object::HostReference(reference)).unwrap();
            vm.heap
                .set_binding(&vm.global, "probe", Some(object))
                .unwrap();
            let failure = vm
                .eval("(let ((saved probe)) (set! probe #f) (car 1))")
                .unwrap_err();
            let snapshot = vm.debugger.failure_snapshot().unwrap().clone();
            vm.collect_garbage();
            assert!(weak.upgrade().is_some());
            assert!(
                vm.inspect("saved", 0)
                    .unwrap()
                    .contains("#<host:diagnostic>")
            );
            assert!(vm.eval("(if)").is_err());
            vm.collect_garbage();
            assert!(weak.upgrade().is_some());
            assert!(
                vm.inspect("saved", 0)
                    .unwrap()
                    .contains("#<host:diagnostic>")
            );
            if submit {
                assert_eq!(vm.eval("42").unwrap().values, ["42"]);
                vm.collect_garbage();
                assert!(weak.upgrade().is_none());
            }
            drop(vm);
            assert!(weak.upgrade().is_none());
            assert_eq!(failure.kind, ErrorKind::Type);
            assert!(snapshot.failure.contains("Expected pair"));
        }
    }
}

#[cfg(test)]
mod cooperative_collection_contract {
    use crate::{RunState, Vm};

    #[test]
    fn automatic_gc_yields_before_finishing_a_wide_live_graph() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define held (make-vector 8192 42))").unwrap();
        vm.start("(+ 20 22)").unwrap();
        let collections = vm.heap.collections;
        vm.since_gc = vm.limits.gc_interval;
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        assert_eq!(
            vm.heap.collections, collections,
            "a single scheduling unit must not finish tracing 8192 live vector entries"
        );
        let result = loop {
            match vm.run_slice(1).unwrap() {
                RunState::Yielded => (),
                RunState::Complete(result) => break result,
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected host wait"),
            }
        };
        assert_eq!(result.values, ["42"]);
        assert_eq!(vm.eval("(vector-ref held 8191)").unwrap().values, ["42"]);
    }
}

#[cfg(test)]
mod source_retirement_tests {
    use super::*;
    use crate::{SourceIdentity, SourceRevision, SourceSpan};
    use triomphe::Arc;

    fn chain(depth: usize, revision: &SourceRevision) -> SourceSpan {
        let mut span = SourceSpan {
            name: crate::SourceName::from_static("retired-location"),
            source: Some(revision.clone()),
            start_byte: 0,
            end_byte: 0,
            line: 1,
            column: 1,
            origin: None,
            expansion: None,
        };
        for _ in 0..depth {
            span = SourceSpan {
                origin: Some(Arc::new(span)),
                source: Some(revision.clone()),
                name: crate::SourceName::from_static("retired-location"),
                start_byte: 0,
                end_byte: 0,
                line: 1,
                column: 1,
                expansion: None,
            };
        }
        span
    }

    #[test]
    fn source_retirement_function_location_does_not_drop_whole_origin_chain() {
        let revision = SourceRevision::try_new(SourceIdentity::text("fixture", "")).unwrap();
        let function = Function {
            locations: vec![Some(chain(512, &revision))],
            ..Default::default()
        };
        let mut retired = RetiredFunction::from(function);
        let mut remaining = 64;
        assert!(
            !retired.release_step(&mut remaining, usize::MAX).unwrap(),
            "one source item synchronously released all nested origins"
        );
        assert!(revision.strong_count() > 1);
        while !retired.release_step(&mut 64, usize::MAX).unwrap() {}
        assert_eq!(revision.strong_count(), 1);
    }
    #[test]
    fn source_retirement_code_sweep_quota_cancel_restart_preserves_owner_and_charges() {
        let revision = SourceRevision::try_new(SourceIdentity::text("fixture", "")).unwrap();
        let mut span = chain(0, &revision);
        for _ in 0..128 {
            span = SourceSpan {
                origin: Some(Arc::new(span)),
                expansion: Some(Arc::new(crate::SourceExpansion {
                    keyword: String::new(),
                    invocation: chain(0, &revision),
                    definition: chain(0, &revision),
                })),
                ..chain(0, &revision)
            };
        }
        let mut vm = Vm::default();
        let base = vm.functions.len();
        vm.insert_code(
            base,
            vec![Function {
                locations: vec![Some(span)],
                ..Default::default()
            }],
        );
        let original_heap = core::mem::replace(&mut vm.heap, Heap::new(16, 1024));
        let mut live = vec![true; vm.functions.len()];
        live[base] = false;
        vm.begin_code_sweep(live).unwrap();
        assert_eq!(
            vm.advance_code_sweep(None).unwrap_err().kind,
            ErrorKind::Resource
        );
        let charged = vm
            .retiring_function
            .as_deref()
            .and_then(Option::as_ref)
            .unwrap()
            .workspace_bytes();
        assert!(charged > 0 && charged <= 1024);
        assert_eq!(vm.heap.bytes, charged);
        let references = revision.strong_count();
        assert!(references > 1);
        vm.begin_code_sweep(vec![true; vm.functions.len()]).unwrap();
        let token = crate::Cancellation::try_new().unwrap();
        token.cancel();
        assert_eq!(
            vm.advance_code_sweep(Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(revision.strong_count(), references);
        assert_eq!(vm.heap.bytes, charged);
        vm.heap = original_heap;
        let base_bytes = vm.heap.bytes;
        vm.heap.update_retirement_workspace(0, charged);
        vm.sweep_code(vec![true; vm.functions.len()], None).unwrap();
        assert_eq!(revision.strong_count(), 1);
        assert_eq!(vm.heap.bytes, base_bytes);
        assert!(vm.retiring_function.as_deref().is_none_or(Option::is_none));
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
}

#[cfg(test)]
mod syntax_retirement_tests {
    use super::*;
    use crate::syntax::{Context, Plan, Template, Wrapped};
    use triomphe::Arc;
    #[test]
    fn syntax_retirement_bytecode_keeps_nested_values_until_slices_retire() {
        let marker: Arc<str> = Arc::from("syntax-retirement");
        let function = Function {
            code: vec![
                Op::SyntaxPlan(Box::new(Plan::Template(Template::Constant(Box::new(
                    Wrapped {
                        datum: Arc::new(compiler::Datum::Vector(
                            (0..4096)
                                .map(|_| {
                                    compiler::Datum::Embedded(Value::Symbol(marker.clone().into()))
                                })
                                .collect(),
                            None,
                        )),
                        context: Arc::new(Context::default()),
                    },
                ))))),
                Op::Return,
            ]
            .into(),
            ..Default::default()
        };
        let mut retired = RetiredFunction::from(function);
        assert!(!retired.release_step(&mut 64, usize::MAX).unwrap());
        assert!(
            Arc::strong_count(&marker) > 1,
            "nested syntax dropped in one unit"
        );
        for _ in 0..100000 {
            let before = Arc::strong_count(&marker);
            let done = retired.release_step(&mut 64, usize::MAX).unwrap();
            assert!(before - Arc::strong_count(&marker) <= 64);
            if done {
                assert_eq!(Arc::strong_count(&marker), 1);
                return;
            }
        }
        panic!("retirement did not finish");
    }
}
