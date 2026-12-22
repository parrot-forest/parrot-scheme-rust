use super::*;
use crate::compiler::syntax_rules::retirement::RetiredSyntax;
use crate::compiler::syntax_rules::root_trace::{OwnedRoots, Source};
use crate::compiler::{Function, Op};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CollectionProgress {
    Pending,
    Complete,
    Invalidated,
}

enum Phase {
    Retired,
    CodeMarks,
    ResetPages(usize),
    ResetSlots(usize),
    Mark,
    SweepSlots(usize),
    SweepPages(usize),
    Done,
}

/// Owned collector position. The caller must also restart when its root or
/// function inputs change; heap writes are checked independently here.
pub(super) struct Collection {
    epoch: u32,
    phase: Phase,
    functions: usize,
    live_code: Vec<bool>,
    roots: Worklist<Value>,
    code_roots: Worklist<usize>,
    children: Worklist<(usize, usize)>,
    code: Option<(usize, usize)>,
    syntax: Option<OwnedRoots>,
    continuation: Option<crate::vm::root_trace::OwnedRoots>,
    failed: bool,
    roots_supplied: bool,
}

/// A detached slot stays charged and unavailable until its payload has retired.
/// It belongs to the heap, so cancellation or dropping a cursor cannot lose it.
pub(super) struct Retired {
    slot: usize,
    object: Object,
    continuation: Option<crate::vm::retirement::RetiredContinuation>,
    syntax: Option<RetiredSyntax>,
}

impl Retired {
    fn new(slot: usize, object: Object) -> Self {
        let mut continuation = None;
        let mut syntax = None;
        let object = match object {
            Object::Continuation(value) => {
                if let Some(last) = triomphe::Arc::into_unique(value) {
                    continuation = Some(crate::vm::retirement::RetiredContinuation::new(
                        triomphe::UniqueArc::into_inner(last),
                    ));
                }
                Object::Eof
            }
            Object::EvaluationEnvironment(imports) => {
                syntax = Some(RetiredSyntax::shared_imports(imports));
                Object::Eof
            }
            Object::Syntax(value) => {
                syntax = Some(RetiredSyntax::wrapped(value));
                Object::Eof
            }
            Object::SyntaxPlan(value) => {
                syntax = Some(RetiredSyntax::plan(value));
                Object::Eof
            }
            object => object,
        };
        Self {
            slot,
            object,
            continuation,
            syntax,
        }
    }
    fn workspace_bytes(&self) -> usize {
        self.continuation
            .as_ref()
            .map_or(0, |c| c.workspace_bytes())
            + self
                .syntax
                .as_ref()
                .map_or(0, RetiredSyntax::workspace_bytes)
    }
    fn release(&mut self, workspace_limit: usize) -> Result<bool> {
        if let Some(continuation) = &mut self.continuation {
            return continuation.advance(64, workspace_limit);
        }
        if let Some(syntax) = &mut self.syntax {
            return syntax.advance(64, workspace_limit);
        }
        Ok(match &mut self.object {
            Object::Vector(values, _) => values.retire(),
            Object::CaseClosure(values) | Object::Condition(values) | Object::Record(_, values) => {
                for _ in 0..64 {
                    if values.pop().is_none() {
                        return Ok(true);
                    }
                }
                values.is_empty()
            }
            Object::RecordType(record) => {
                for _ in 0..64 {
                    if record.fields.pop().is_none() {
                        return Ok(true);
                    }
                }
                record.fields.is_empty()
            }
            Object::Env { bindings, .. } => {
                for _ in 0..64 {
                    if bindings.pop_first().is_none() {
                        return Ok(true);
                    }
                }
                bindings.is_empty()
            }
            Object::Hashtable(table) => table.retire_entries(),
            // Recursive syntax and continuation owners were detached above.
            _ => true,
        })
    }
}

impl Heap {
    pub(crate) fn collection_unchanged(&self) -> bool {
        !self.collection_dirty
    }
    pub(crate) fn discard_collection(&mut self) {
        if let Some(collection) = self.collection.as_mut() {
            if collection.roots.is_empty()
                && collection.continuation.is_none()
                && collection.syntax.is_none()
            {
                self.collection = None;
            } else {
                // Reuse the old owner; repeated discard must not replace roots.
                collection.phase = Phase::Retired;
            }
        }
    }
    pub(crate) fn has_retired_collection(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|c| matches!(c.phase, Phase::Retired))
    }
    pub(crate) fn retire_collection_slice(
        &mut self,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        if let Some(token) = cancellation {
            token.check()?;
        }
        let Some(collection) = self.collection.as_mut() else {
            return Ok(());
        };
        if !matches!(collection.phase, Phase::Retired) {
            return Ok(());
        }
        if !collection.roots.is_empty() {
            collection.roots.retire_slice(64);
            if collection.roots.is_empty()
                && collection.continuation.is_none()
                && collection.syntax.is_none()
            {
                self.collection = None;
            }
            return Ok(());
        }
        if let Some(source) = &mut collection.continuation {
            let before = source.retirement_workspace_bytes();
            let limit = before.saturating_add(self.max_bytes.saturating_sub(self.bytes));
            let result = source.retire_slice(limit);
            // A partial workspace allocation can survive a later refusal.
            self.bytes = self.bytes - before + source.retirement_workspace_bytes();
            if !result? {
                return Ok(());
            }
            collection.continuation = None;
            if collection.syntax.is_none() {
                self.collection = None;
            }
            return Ok(());
        }
        if let Some(source) = &mut collection.syntax {
            let before = source.retirement_workspace_bytes();
            let limit = before.saturating_add(self.max_bytes.saturating_sub(self.bytes));
            let result = source.retire_slice(limit);
            self.bytes = self.bytes - before + source.retirement_workspace_bytes();
            if !result? {
                return Ok(());
            }
            collection.syntax = None;
        }
        self.collection = None;
        Ok(())
    }
    pub(crate) fn supply_collection_roots(
        &mut self,
        roots: &mut Worklist<Value>,
        code_roots: &mut Worklist<usize>,
    ) -> Result<()> {
        roots.check()?;
        code_roots.check()?;
        let Some(collection) = self.collection.as_mut() else {
            return Err(Error::try_message(
                ErrorKind::State,
                "No heap collection is active",
            ));
        };
        if !matches!(collection.phase, Phase::CodeMarks)
            || !collection.live_code.is_empty()
            || collection.failed
            || collection.roots_supplied
            || !collection.roots.is_empty()
            || !collection.code_roots.is_empty()
            || self.collection_dirty
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Heap roots cannot replace an active mark",
            ));
        }
        // Validate both inputs and the receiver before moving either queue.
        // On refusal the caller retains every root for its own retirement path.
        collection.roots = core::mem::replace(roots, Worklist::new());
        collection.code_roots = core::mem::replace(code_roots, Worklist::new());
        collection.roots_supplied = true;
        Ok(())
    }
    pub(crate) fn begin_empty_collection(
        &mut self,
        functions: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        if let Some(token) = cancellation {
            token.check()?;
        }
        if self.collection.is_some() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Old heap collection must be discarded and retired first",
            ));
        }
        let mut live_code = Vec::new();
        live_code
            .try_reserve_exact(functions)
            .map_err(|_| Error::allocation_failed("GC code marks allocation failed"))?;
        if self.retiring.is_none() {
            let slot =
                <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(None)
                    .map_err(|_| Error::allocation_failed("GC retirement slot allocation failed"))?;
            self.retiring = Some(slot);
        }
        let col = <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(
            Collection {
                epoch: 0,
                phase: Phase::CodeMarks,
                functions,
                live_code,
                roots: Worklist::new(),
                code_roots: Worklist::new(),
                children: Worklist::new(),
                code: None,
                syntax: None,
                continuation: None,
                failed: false,
                roots_supplied: false,
            },
        )
        .map_err(|_| Error::allocation_failed("GC collection allocation failed"))?;
        self.collection_dirty = false;
        self.collection = Some(col);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn begin_collection(
        &mut self,
        mut roots: Worklist<Value>,
        mut code_roots: Worklist<usize>,
        functions: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        // Synchronous test fixture: production creates an empty cursor and
        // supplies borrowed queues only after enumerating the VM's roots.
        if let Some(token) = cancellation {
            token.check()?;
        }
        roots.check()?;
        code_roots.check()?;
        self.discard_collection();
        while self.has_retired_collection() {
            self.retire_collection_slice(cancellation)?;
        }
        // The synchronous fixture already checked cancellation above. Avoid
        // consuming an extra poll before the first epoch-reset page.
        self.begin_empty_collection(functions, None)?;
        self.supply_collection_roots(&mut roots, &mut code_roots)
    }

    pub(crate) fn advance_collection(
        &mut self,
        functions: &[Function],
        budget: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<CollectionProgress> {
        let Some(mut collection) = self.collection.take() else {
            return Err(Error::try_message(
                ErrorKind::State,
                "No heap collection is active",
            ));
        };
        let result = collection.advance(self, functions, budget, cancellation);
        self.collection = Some(collection);
        result
    }

    pub(crate) fn finish_collection(&mut self) -> Result<Vec<bool>> {
        if !self
            .collection
            .as_ref()
            .is_some_and(|c| matches!(c.phase, Phase::Done) && !c.failed)
            || self.collection_dirty
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "Heap collection is incomplete",
            ));
        }
        Ok(self.collection.take().unwrap().live_code)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn retiring_ref(&self) -> Option<&Retired> {
        self.retiring.as_deref().and_then(Option::as_ref)
    }

    fn retire_slot_step(&mut self) -> Result<bool> {
        if let Some(retired) = self.retiring.as_deref_mut().and_then(Option::as_mut) {
            let before = retired.workspace_bytes();
            let limit = before.saturating_add(self.max_bytes.saturating_sub(self.bytes));
            let result = retired.release(limit);
            // Even a refusal can retain already prepared links. Account for
            // those before returning, and retain the original slot charge.
            self.bytes = self.bytes - before + retired.workspace_bytes();
            if !result? {
                return Ok(false);
            }
        }
        if let Some(retired) = self.retiring.as_deref_mut().and_then(Option::take) {
            let slot = &mut self.slots[retired.slot];
            slot.source = None;
            self.bytes -= slot.bytes;
            slot.bytes = 0;
            slot.logical_bytes = 0;
            self.live -= 1;
            self.free.push(retired.slot);
            // A host destructor may unwind. Commit the slot and charge first.
            drop(retired.object);
        }
        Ok(true)
    }
}

impl Collection {
    /// One unit visits at most 64 mark entries, instructions or slots, or one
    /// 256-cell pair page. Syntax traversal uses at most one 64-position page
    /// per unit. Continuation and dynamic roots use their own 64-position page.
    fn advance(
        &mut self,
        heap: &mut Heap,
        functions: &[Function],
        budget: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<CollectionProgress> {
        if self.failed || matches!(self.phase, Phase::Retired) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Failed heap collection cannot resume",
            ));
        }
        if heap.collection_dirty || functions.len() != self.functions {
            self.failed = true;
            return Ok(CollectionProgress::Invalidated);
        }
        for _ in 0..budget {
            if matches!(self.phase, Phase::Done) {
                return Ok(CollectionProgress::Complete);
            }
            let result = cancellation
                .map_or(Ok(()), crate::Cancellation::check)
                .and_then(|()| self.step(heap, functions, cancellation));
            if let Err(error) = result {
                self.failed = true;
                return Err(error);
            }
        }
        Ok(if matches!(self.phase, Phase::Done) {
            CollectionProgress::Complete
        } else {
            CollectionProgress::Pending
        })
    }

    fn step(
        &mut self,
        heap: &mut Heap,
        functions: &[Function],
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        loop {
            match self.phase {
                Phase::Retired => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "No heap collection is active",
                    ));
                }
                Phase::CodeMarks => {
                    if self.live_code.len() < self.functions {
                        self.live_code
                            .resize((self.live_code.len() + 64).min(self.functions), false);
                        return Ok(());
                    }
                    if heap.mark_epoch == u32::MAX {
                        self.phase = Phase::ResetPages(0);
                    } else {
                        heap.mark_epoch += 1;
                        self.epoch = heap.mark_epoch;
                        self.phase = Phase::Mark;
                    }
                }
                Phase::ResetPages(start) => {
                    let empty = heap.pages.is_empty();
                    self.phase = match heap.pages.clear_epoch_block(start) {
                        Some(next) => Phase::ResetPages(next),
                        None => Phase::ResetSlots(0),
                    };
                    if !empty {
                        return Ok(());
                    }
                }
                Phase::ResetSlots(start) => {
                    let end = start.saturating_add(64).min(heap.slots.len());
                    for slot in &mut heap.slots[start..end] {
                        slot.mark_epoch = 0;
                    }
                    if end == heap.slots.len() {
                        heap.mark_epoch = 1;
                        self.epoch = 1;
                        self.phase = Phase::Mark;
                    } else {
                        self.phase = Phase::ResetSlots(end);
                    }
                    return Ok(());
                }
                Phase::Mark => return self.mark_block(heap, functions, cancellation),
                Phase::SweepSlots(start) => {
                    if !heap.retire_slot_step()? {
                        return Ok(());
                    }
                    let mut index = start;
                    for _ in 0..64 {
                        let Some(slot) = heap.slots.get_mut(index) else {
                            self.phase = Phase::SweepPages(0);
                            return Ok(());
                        };
                        if slot.object.is_some() && slot.mark_epoch != self.epoch {
                            let object = slot.object.take().unwrap();
                            if heap.scalar_fill.is_some_and(|(id, _)| id == index) {
                                heap.scalar_fill = None;
                            }
                            if heap.filling == Some(index) {
                                // Retirement owns the bitmap and the slot charge until the final step.
                                heap.filling = None;
                            }
                            let host = matches!(object, Object::HostReference(_));
                            let slot_box = heap
                                .retiring
                                .as_deref_mut()
                                .expect("GC retirement slot pre-allocated");
                            *slot_box = Some(Retired::new(index, object));
                            index += 1;
                            self.phase = Phase::SweepSlots(index);
                            // Continuations always start on their own unit: at most
                            // 64 retirement operations, regardless of tree depth.
                            let active = slot_box.as_ref().unwrap();
                            if active.continuation.is_some() || active.syntax.is_some() {
                                return Ok(());
                            }
                            // Finish this slot before yielding. A last host reference
                            // may run arbitrary Drop code, so return to the scheduler
                            // before releasing another one or polling cancellation.
                            if !heap.retire_slot_step()? || host {
                                return Ok(());
                            }
                        } else {
                            index += 1;
                        }
                    }
                    self.phase = Phase::SweepSlots(index);
                    return Ok(());
                }
                Phase::SweepPages(index) => {
                    if heap
                        .pages
                        .sweep_page(index, self.epoch, &mut heap.live, &mut heap.bytes)
                    {
                        self.phase = Phase::SweepPages(index + 1);
                    } else {
                        heap.collections += 1;
                        self.phase = Phase::Done;
                    }
                    return Ok(());
                }
                Phase::Done => return Ok(()),
            }
        }
    }

    fn mark_block(
        &mut self,
        heap: &mut Heap,
        functions: &[Function],
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        for _ in 0..64 {
            if let Some(continuation) = &mut self.continuation {
                if continuation.advance(&mut self.roots, &mut self.code_roots, cancellation)? {
                    self.continuation = None;
                }
                return Ok(());
            }
            if let Some(syntax) = &mut self.syntax {
                if syntax.advance(&mut self.roots, cancellation)? {
                    self.syntax = None;
                }
                return Ok(());
            }
            self.roots.check()?;
            self.code_roots.check()?;
            self.children.check()?;
            if let Some(value) = self.roots.pop() {
                if let Value::Object(id) = value {
                    if id & SHARED_TAG != 0 {
                        continue;
                    }
                    if id & PAGE_TAG != 0 {
                        heap.pages.trace(id, self.epoch, &mut self.roots);
                        continue;
                    }
                    let slot = &mut heap.slots[id];
                    if slot.mark_epoch == self.epoch {
                        continue;
                    }
                    if let Some(object) = &slot.object {
                        slot.mark_epoch = self.epoch;
                        if let Object::Closure { function, .. } = object {
                            self.code_roots.push(*function);
                        }
                        match object {
                            Object::Continuation(target) => {
                                self.continuation =
                                    Some(crate::vm::root_trace::OwnedRoots::new(target.clone())?);
                            }
                            Object::Syntax(syntax) => {
                                self.syntax =
                                    Some(OwnedRoots::new(Source::Datum(syntax.datum.clone()))?);
                            }
                            Object::SyntaxPlan(plan) => {
                                self.syntax = Some(OwnedRoots::new(Source::Plan(plan.clone()))?);
                            }
                            _ => object.direct_children(&mut self.roots, cancellation)?,
                        }
                        match object {
                            Object::Port(p) if p.first_text_mark().is_some() => {
                                self.children.push((id, 0));
                            }
                            Object::Vector(_, _)
                            | Object::CaseClosure(_)
                            | Object::Condition(_)
                            | Object::Record(_, _)
                            | Object::Hashtable(_)
                            | Object::Env { .. }
                            | Object::LexicalEnv { .. } => {
                                self.children.push((id, 0));
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }
            if let Some((id, start)) = self.children.pop() {
                let next = match heap.slots[id].object.as_ref().unwrap() {
                    Object::Vector(xs, _) => {
                        let end = start.saturating_add(32).min(xs.len());
                        for i in start..end {
                            self.roots.push(xs[i].clone());
                        }
                        (end < xs.len()).then_some(end)
                    }
                    Object::CaseClosure(xs) | Object::Condition(xs) | Object::Record(_, xs) => {
                        let end = start.saturating_add(32).min(xs.len());
                        self.roots.extend_from_slice(&xs[start..end]);
                        (end < xs.len()).then_some(end)
                    }
                    Object::Port(p) => p.trace_bookmarks(start, &mut self.roots),
                    Object::Hashtable(table) => table.trace_entries(start, &mut self.roots),
                    Object::Env { bindings, .. } => {
                        let end = start.saturating_add(32).min(bindings.len());
                        for index in start..end {
                            if let Some((_, Some(value))) = bindings.entry_at(index) {
                                self.roots.push(value.clone());
                            }
                        }
                        (end < bindings.len()).then_some(end)
                    }
                    Object::LexicalEnv { slots, .. } => {
                        let end = start.saturating_add(32).min(slots.len());
                        for value in slots[start..end].iter().flatten() {
                            self.roots.push(value.clone());
                        }
                        (end < slots.len()).then_some(end)
                    }
                    _ => unreachable!("Only indexed children are deferred"),
                };
                if let Some(end) = next {
                    self.children.push((id, end));
                }
                continue;
            }
            if let Some((id, ip)) = self.code {
                if let Some(op) = functions[id].code.get(ip) {
                    self.code = Some((id, ip + 1));
                    match op {
                        Op::Closure(id)
                        | Op::BindValues { function: id, .. }
                        | Op::InvokeLibrary {
                            function: Some(id), ..
                        } => self.code_roots.push(*id),
                        Op::SyntaxPlan(_) => {
                            self.syntax = Some(OwnedRoots::new(Source::Code(
                                functions[id].code.clone(),
                                ip,
                            ))?);
                        }
                        _ => {}
                    }
                } else {
                    self.code = None;
                }
                continue;
            }
            if let Some(id) = self.code_roots.pop() {
                if id & (SHARED_FN_TAG | COMPILED_FN_TAG) != 0 {
                    continue;
                }
                if !self.live_code.get(id).copied().unwrap_or(true) {
                    self.live_code[id] = true;
                    self.code = Some((id, 0));
                }
                continue;
            }
            self.phase = Phase::SweepSlots(0);
            break;
        }
        self.roots.check()?;
        self.code_roots.check()?;
        self.children.check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec};

    fn finish(heap: &mut Heap, functions: &[Function]) -> usize {
        for slices in 1..100_000 {
            if heap.advance_collection(functions, 1, None).unwrap() == CollectionProgress::Complete
            {
                return slices;
            }
        }
        panic!("collection did not finish");
    }

    #[test]
    fn wide_live_graph_yields_and_preserves_the_last_child_until_mark_complete() {
        let mut heap = Heap::new(32, 4 << 20);
        let leaf = heap.alloc(Object::Eof).unwrap();
        let mut values = vec![Value::Nil; 8192];
        values[8191] = leaf.clone();
        let root = heap.alloc(Object::Vector(values.into(), true)).unwrap();
        let garbage = heap.alloc(Object::Eof).unwrap();
        heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        assert_eq!(
            heap.advance_collection(&[], 0, None).unwrap(),
            CollectionProgress::Pending
        );
        assert_eq!(
            heap.advance_collection(&[], 1, None).unwrap(),
            CollectionProgress::Pending
        );
        assert_eq!(heap.collections, 0);
        assert_eq!(heap.finish_collection().unwrap_err().kind, ErrorKind::State);
        while matches!(heap.collection.as_ref().unwrap().phase, Phase::Mark) {
            assert!(heap.get(&garbage).is_ok());
            heap.advance_collection(&[], 1, None).unwrap();
        }
        finish(&mut heap, &[]);
        assert_eq!(heap.collections, 1);
        assert!(heap.finish_collection().unwrap().is_empty());
        assert!(heap.get(&root).is_ok() && heap.get(&leaf).is_ok());
        assert!(heap.get(&garbage).is_err());
    }

    #[test]
    fn long_bytecode_traversal_resumes_and_marks_cyclic_function_edges() {
        let mut heap = Heap::new(8, 1 << 20);
        let garbage = heap.alloc(Object::Eof).unwrap();
        let mut code = vec![Op::Return; 8192];
        code.push(Op::Closure(1));
        let functions = [
            Function {
                code: code.into(),
                ..Function::default()
            },
            Function {
                code: vec![Op::Closure(0)].into(),
                ..Function::default()
            },
            Function::default(),
        ];
        heap.begin_collection(Worklist::new(), vec![0].into(), functions.len(), None)
            .unwrap();
        assert_eq!(
            heap.advance_collection(&functions, 1, None).unwrap(),
            CollectionProgress::Pending
        );
        assert_eq!(heap.collections, 0);
        assert!(finish(&mut heap, &functions) > 128);
        assert_eq!(heap.finish_collection().unwrap(), [true, true, false]);
        assert!(heap.get(&garbage).is_err());
    }

    #[test]
    fn graph_mutations_invalidate_old_marks_before_any_sweep_and_retry_safely() {
        for mutation in 0..8 {
            let mut heap = Heap::new(64, 4 << 20);
            let leaf = heap.alloc(Object::Eof).unwrap();
            let pair = heap
                .alloc(Object::Pair(Value::Nil, Value::Nil, true))
                .unwrap();
            let paged = heap.sequence_pair(Value::Nil, Value::Nil).unwrap();
            let vector = heap
                .alloc(Object::Vector(vec![Value::Nil; 8192].into(), true))
                .unwrap();
            let env = heap
                .alloc(Object::Env {
                    parent: None,
                    bindings: EnvBindings::default(),
                })
                .unwrap();
            let roots = vec![pair.clone(), paged.clone(), vector.clone(), env.clone()];
            heap.begin_collection(roots.clone().into(), Worklist::new(), 0, None)
                .unwrap();
            heap.advance_collection(&[], 1, None).unwrap();
            match mutation {
                0 => {
                    heap.alloc(Object::Pair(leaf.clone(), Value::Nil, true))
                        .unwrap();
                }
                1 => heap
                    .set_vector_element(&vector, 8191, leaf.clone())
                    .unwrap(),
                2 => heap.writable_vector(&vector).unwrap()[0] = leaf.clone(),
                3 => heap.set_binding(&env, "new", Some(leaf.clone())).unwrap(),
                4 => heap
                    .replace(&pair, Object::Pair(leaf.clone(), Value::Nil, true))
                    .unwrap(),
                5 => heap
                    .replace(&paged, Object::Pair(leaf.clone(), Value::Nil, true))
                    .unwrap(),
                6 => {
                    heap.sequence_pair(leaf.clone(), paged.clone()).unwrap();
                }
                7 => {
                    heap.set_binding(&env, "old", None).unwrap();
                    heap.set_binding(&env, "old", Some(leaf.clone())).unwrap();
                }
                _ => unreachable!(),
            }
            let before = (heap.collections, heap.live, heap.bytes, heap.free.len());
            assert_eq!(
                heap.advance_collection(&[], 1, None).unwrap(),
                CollectionProgress::Invalidated,
                "mutation {mutation}"
            );
            assert_eq!(
                (heap.collections, heap.live, heap.bytes, heap.free.len()),
                before
            );
            assert_eq!(heap.finish_collection().unwrap_err().kind, ErrorKind::State);
            heap.begin_collection(roots.into(), Worklist::new(), 0, None)
                .unwrap();
            finish(&mut heap, &[]);
            heap.finish_collection().unwrap();
            if matches!(mutation, 1..=5 | 7) {
                assert!(heap.get(&leaf).is_ok());
            }
            assert_eq!(heap.collections, 1);
        }
    }

    #[test]
    fn cancellation_poisoning_preserves_heap_and_fresh_attempt_ignores_old_marks() {
        let mut heap = Heap::new(32, 4 << 20);
        let root = heap
            .alloc(Object::Vector(vec![Value::Nil; 8192].into(), true))
            .unwrap();
        let garbage = heap.alloc(Object::Eof).unwrap();
        heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        heap.advance_collection(&[], 1, None).unwrap();
        let before = (heap.live, heap.bytes, heap.collections);
        let cancel = crate::Cancellation::default();
        cancel.cancel();
        assert_eq!(
            heap.advance_collection(&[], 1, Some(&cancel))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(
            heap.advance_collection(&[], 1, None).unwrap_err().kind,
            ErrorKind::State
        );
        assert_eq!((heap.live, heap.bytes, heap.collections), before);
        heap.begin_collection(vec![garbage.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        finish(&mut heap, &[]);
        heap.finish_collection().unwrap();
        assert!(heap.get(&root).is_err() && heap.get(&garbage).is_ok());
    }

    #[test]
    fn interrupted_wide_retirement_keeps_its_slot_charged_and_reclaims_it_once() {
        for environment in [false, true] {
            let mut heap = Heap::new(32, 8 << 20);
            let keep = heap.alloc(Object::Eof).unwrap();
            let dead = if environment {
                let mut bindings = EnvBindings::default();
                for index in 0..4096 {
                    bindings
                        .insert(&format!("v{index:05}"), Some(Value::Nil))
                        .unwrap();
                }
                Object::Env {
                    parent: None,
                    bindings,
                }
            } else {
                Object::Vector(vec![Value::Nil; 8192].into(), true)
            };
            let dead = heap.alloc(dead).unwrap();
            let Value::Object(id) = dead else {
                unreachable!()
            };
            let source = crate::SourceText::new("retired.ss", "x").span(0, 1);
            heap.set_source(&dead, Some(&source)).unwrap();
            let before = heap.bytes;
            heap.begin_collection(vec![keep.clone()].into(), Worklist::new(), 0, None)
                .unwrap();
            for _ in 0..32 {
                heap.advance_collection(&[], 1, None).unwrap();
                if heap.retiring_ref().is_some() {
                    break;
                }
            }
            assert!(heap.retiring_ref().is_some());
            assert_eq!(heap.bytes, before);
            assert_eq!(heap.live, 2);
            assert!(!heap.free.contains(&id));
            let token = crate::Cancellation::default();
            token.cancel();
            assert_eq!(
                heap.advance_collection(&[], 1, Some(&token))
                    .unwrap_err()
                    .kind,
                ErrorKind::Cancelled
            );
            assert!(heap.retiring_ref().is_some());
            let new = heap.alloc(Object::Eof).unwrap();
            assert_ne!(new, dead);
            heap.begin_collection(
                vec![keep.clone(), new.clone()].into(),
                Worklist::new(),
                0,
                None,
            )
            .unwrap();
            assert!(finish(&mut heap, &[]) > 32);
            heap.finish_collection().unwrap();
            assert!(heap.retiring_ref().is_none());
            assert_eq!(heap.live, 2);
            assert_eq!(heap.free.iter().filter(|&&v| v == id).count(), 1);
            assert_eq!(
                heap.bytes,
                heap.slots.iter().map(|s| s.bytes).sum::<usize>()
            );
            assert!(heap.get(&keep).is_ok() && heap.get(&new).is_ok());
            assert!(heap.source(&dead).is_none());
            heap.collect(vec![]);
            assert_eq!((heap.live, heap.bytes), (0, 0));
        }
    }

    #[test]
    fn epoch_reset_and_paged_sweep_are_resumable_without_stale_retention() {
        let mut heap = Heap::new(2048, 8 << 20);
        let mut keep = Value::Nil;
        for _ in 0..900 {
            keep = heap.sequence_pair(Value::Nil, keep).unwrap();
        }
        let mut garbage = Value::Nil;
        for _ in 0..900 {
            garbage = heap.sequence_pair(Value::Nil, garbage).unwrap();
        }
        heap.mark_epoch = u32::MAX;
        heap.begin_collection(vec![keep.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        let mut sweeps = 0;
        loop {
            let old_live = heap.live;
            let state = heap.advance_collection(&[], 1, None).unwrap();
            assert!(old_live - heap.live <= 256);
            sweeps += usize::from(heap.live < old_live);
            if state == CollectionProgress::Complete {
                break;
            }
        }
        assert!(sweeps >= 4);
        heap.finish_collection().unwrap();
        assert_eq!(heap.live, 900);
        assert!(heap.get(&keep).is_ok() && heap.get(&garbage).is_err());
        assert_eq!(heap.mark_epoch, 1);
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }
}

#[cfg(test)]
mod continuation_retirement_tests {
    use super::*;
    use alloc::vec;
    use triomphe::Arc;

    #[test]
    fn shared_owners_two_retirements_transfer_exactly_one_continuation() {
        let marker = Arc::<str>::from("shared-retirement");
        let value = Arc::new(crate::vm::retirement::fixture(0, 4096, &marker));
        let mut first = Retired::new(0, Object::Continuation(value.clone()));
        let mut last = Retired::new(1, Object::Continuation(value));
        assert!(first.release(usize::MAX).unwrap());
        assert!(
            last.continuation.is_some(),
            "last reference must transfer to the slice cursor"
        );
        drop(first);
        loop {
            let before = Arc::strong_count(&marker);
            let done = last.release(usize::MAX).unwrap();
            assert!(before - Arc::strong_count(&marker) <= 64);
            if done {
                break;
            }
        }
        assert_eq!(Arc::strong_count(&marker), 1);
    }

    #[test]
    fn continuation_retirement_keeps_slot_and_workspace_charged_through_refusal() {
        let mut heap = Heap::new(32, 8 << 20);
        let keep = heap.alloc(Object::Eof).unwrap();
        let symbol: Arc<str> = Arc::from("charged");
        let dead = heap
            .alloc(Object::Continuation(Arc::new(
                crate::vm::retirement::fixture(32, 4096, &symbol),
            )))
            .unwrap();
        let Value::Object(id) = dead else {
            unreachable!()
        };
        let original = heap.bytes;
        heap.begin_collection(vec![keep.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        for _ in 0..1000 {
            heap.advance_collection(&[], 1, None).unwrap();
            if heap.retiring_ref().is_some() {
                break;
            }
        }
        assert!(heap.retiring_ref().is_some());
        assert_eq!(heap.bytes, original);
        assert_eq!(heap.live, 2);
        heap.max_bytes = original;
        let error = heap.advance_collection(&[], 1, None).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(heap.bytes, original);
        assert!(heap.retiring_ref().is_some());
        assert!(!heap.free.contains(&id));
        heap.max_bytes = 8 << 20;
        heap.begin_collection(vec![keep.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        for _ in 0..1000 {
            heap.advance_collection(&[], 1, None).unwrap();
            if heap.retiring_ref().unwrap().workspace_bytes() > 0 {
                break;
            }
        }
        let workspace = heap.retiring_ref().unwrap().workspace_bytes();
        assert!(workspace > 0);
        assert_eq!(heap.bytes, original + workspace);
        let token = crate::Cancellation::default();
        token.cancel();
        assert_eq!(
            heap.advance_collection(&[], 1, Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(heap.bytes, original + workspace);
        let fresh = heap.alloc(Object::Eof).unwrap();
        assert_ne!(fresh, dead);
        heap.begin_collection(
            vec![keep.clone(), fresh.clone()].into(),
            Worklist::new(),
            0,
            None,
        )
        .unwrap();
        let mut done = false;
        for _ in 0..10000 {
            if heap.advance_collection(&[], 1, None).unwrap() == CollectionProgress::Complete {
                done = true;
                break;
            }
        }
        assert!(done);
        heap.finish_collection().unwrap();
        assert!(heap.retiring_ref().is_none());
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(heap.free.iter().filter(|&&v| v == id).count(), 1);
        assert_eq!(heap.live, 2);
        assert_eq!(
            heap.bytes,
            heap.slots.iter().map(|s| s.bytes).sum::<usize>()
        );
        assert!(heap.get(&keep).is_ok() && heap.get(&fresh).is_ok());
    }

    #[test]
    fn shared_continuation_retirement_never_mutates_a_live_owner() {
        let mut heap = Heap::new(32, 8 << 20);
        let symbol: Arc<str> = Arc::from("shared");
        let continuation = Arc::new(crate::vm::retirement::fixture(8, 128, &symbol));
        let count = Arc::strong_count(&symbol);
        heap.alloc(Object::Continuation(continuation.clone()))
            .unwrap();
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
        assert_eq!(Arc::strong_count(&continuation), 1);
        assert_eq!(Arc::strong_count(&symbol), count);
        drop(continuation);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }
}

#[cfg(test)]
mod heap_roots_retirement_tests {
    use super::*;
    use alloc::vec;
    use triomphe::Arc;
    #[test]
    fn discarded_heap_cursor_keeps_wide_roots_until_maintenance() {
        let mut heap = Heap::new(32, 1 << 20);
        let symbol = Arc::<str>::from("old-heap-root");
        heap.begin_collection(
            vec![Value::Symbol(symbol.clone().into()); 4096].into(),
            Worklist::new(),
            0,
            None,
        )
        .unwrap();
        heap.discard_collection();
        assert_eq!(
            Arc::strong_count(&symbol),
            4097,
            "discard synchronously released old heap roots"
        );
    }

    #[test]
    fn heap_roots_retirement_preserves_retries_and_releases_at_most_64_without_marking() {
        for width in [65_usize, 4096] {
            let mut heap = Heap::new(32, 1 << 20);
            let symbol = Arc::<str>::from("bounded-heap-root");
            heap.begin_collection(
                vec![Value::Symbol(symbol.clone().into()); width].into(),
                Worklist::new(),
                0,
                None,
            )
            .unwrap();
            // Failed marking does not prevent cleanup, and stale object IDs
            // must never be interpreted during retirement.
            heap.collection.as_mut().unwrap().failed = true;
            heap.collection
                .as_mut()
                .unwrap()
                .roots
                .push(Value::Object(usize::MAX));
            let before = (heap.collections, heap.live, heap.bytes, heap.mark_epoch);
            for _ in 0..3 {
                heap.discard_collection();
                assert_eq!(
                    heap.begin_empty_collection(0, None).unwrap_err().kind,
                    ErrorKind::State
                );
                assert_eq!(
                    heap.advance_collection(&[], 1, None).unwrap_err().kind,
                    ErrorKind::State
                );
                assert_eq!(heap.finish_collection().unwrap_err().kind, ErrorKind::State);
            }
            let token = crate::Cancellation::default();
            token.cancel();
            assert_eq!(
                heap.retire_collection_slice(Some(&token)).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            assert_eq!(Arc::strong_count(&symbol), width + 1);
            let mut slices = 0;
            while heap.has_retired_collection() {
                let n = Arc::strong_count(&symbol);
                heap.retire_collection_slice(None).unwrap();
                assert!(n - Arc::strong_count(&symbol) <= 64);
                slices += 1;
                assert!(slices < 100);
            }
            assert_eq!(slices, (width + 1).div_ceil(64));
            assert_eq!(Arc::strong_count(&symbol), 1);
            assert_eq!(
                (heap.collections, heap.live, heap.bytes, heap.mark_epoch),
                before
            );
            heap.begin_empty_collection(0, None).unwrap();
            for _ in 0..16 {
                if heap.advance_collection(&[], 1, None).unwrap() == CollectionProgress::Complete {
                    break;
                }
            }
            assert!(heap.finish_collection().unwrap().is_empty());
        }
    }
    #[test]
    fn heap_roots_retirement_supply_refusals_preserve_both_queues_and_old_receiver() {
        for state in 0..8 {
            let mut heap = Heap::new(32, 1 << 20);
            let symbol = Arc::<str>::from("unaccepted-roots");
            let old_symbol = Arc::<str>::from("existing-roots");
            let mut roots: Worklist<Value> =
                vec![Value::Symbol(symbol.clone().into()); 4096].into();
            let mut code: Worklist<usize> = vec![17; 4096].into();
            if state != 0 {
                heap.begin_empty_collection(1, None).unwrap();
            }
            match state {
                0 => {}
                1 => heap.collection_dirty = true,
                2 => heap.collection.as_mut().unwrap().failed = true,
                3 => heap.collection.as_mut().unwrap().live_code.push(false),
                4 => heap.collection.as_mut().unwrap().phase = Phase::Mark,
                5 => heap
                    .supply_collection_roots(&mut Worklist::new(), &mut Worklist::new())
                    .unwrap(),
                6 => heap
                    .collection
                    .as_mut()
                    .unwrap()
                    .roots
                    .push(Value::Symbol(old_symbol.clone().into())),
                7 => heap.collection.as_mut().unwrap().code_roots.push(19),
                _ => unreachable!(),
            }
            for _ in 0..3 {
                assert_eq!(
                    heap.supply_collection_roots(&mut roots, &mut code)
                        .unwrap_err()
                        .kind,
                    ErrorKind::State
                );
                assert_eq!(Arc::strong_count(&symbol), 4097);
                assert!(!roots.is_empty() && !code.is_empty());
                assert_eq!(
                    Arc::strong_count(&old_symbol),
                    if state == 6 { 2 } else { 1 }
                );
            }
            if state == 7 {
                assert_eq!(heap.collection.as_mut().unwrap().code_roots.pop(), Some(19));
            }
            heap.discard_collection();
            while heap.has_retired_collection() {
                heap.retire_collection_slice(None).unwrap();
            }
            heap.begin_empty_collection(1, None).unwrap();
            heap.supply_collection_roots(&mut roots, &mut code).unwrap();
            assert!(roots.is_empty() && code.is_empty());
            assert_eq!(Arc::strong_count(&symbol), 4097);
            heap.discard_collection();
            while heap.has_retired_collection() {
                heap.retire_collection_slice(None).unwrap();
            }
            assert_eq!(Arc::strong_count(&symbol), 1);
        }
    }
    #[test]
    fn heap_roots_retirement_empty_start_never_overwrites_active_or_retired_owner() {
        let mut heap = Heap::new(32, 1 << 20);
        let symbol = Arc::<str>::from("start-refusal");
        heap.begin_collection(
            vec![Value::Symbol(symbol.clone().into()); 4096].into(),
            Worklist::new(),
            0,
            None,
        )
        .unwrap();
        assert_eq!(
            heap.begin_empty_collection(0, None).unwrap_err().kind,
            ErrorKind::State
        );
        assert_eq!(Arc::strong_count(&symbol), 4097);
        heap.discard_collection();
        let token = crate::Cancellation::default();
        token.cancel();
        assert_eq!(
            heap.begin_empty_collection(0, Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(Arc::strong_count(&symbol), 4097);
        while heap.has_retired_collection() {
            heap.retire_collection_slice(None).unwrap();
        }
        assert_eq!(
            heap.begin_empty_collection(usize::MAX, None)
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        assert!(heap.collection.is_none());
        heap.begin_empty_collection(0, None).unwrap();
        for _ in 0..16 {
            if heap.advance_collection(&[], 1, None).unwrap() == CollectionProgress::Complete {
                break;
            }
        }
        heap.finish_collection().unwrap();
    }
}

#[cfg(test)]
mod continuation_source_tests {
    use super::*;
    use alloc::vec;
    use triomphe::Arc;
    #[test]
    fn continuation_source_last_owner_never_drops_the_whole_tree_in_one_cleanup_slice() {
        let mut heap = Heap::new(32, 8 << 20);
        let symbol = Arc::<str>::from("last-cursor-owner");
        let root = heap
            .alloc(Object::Continuation(Arc::new(
                crate::vm::retirement::fixture(0, 4096, &symbol),
            )))
            .unwrap();
        heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        for _ in 0..100 {
            heap.advance_collection(&[], 1, None).unwrap();
            if heap.collection.as_ref().unwrap().continuation.is_some() {
                break;
            }
        }
        assert!(heap.collection.as_ref().unwrap().continuation.is_some());
        heap.replace(&root, Object::Eof).unwrap();
        let before = Arc::strong_count(&symbol);
        heap.discard_collection();
        assert_eq!(
            Arc::strong_count(&symbol),
            before,
            "discard dropped last continuation owner"
        );
        for _ in 0..1000 {
            if !heap.has_retired_collection() {
                break;
            }
            let n = Arc::strong_count(&symbol);
            heap.retire_collection_slice(None).unwrap();
            assert!(
                n - Arc::strong_count(&symbol) <= 64,
                "cleanup released entire continuation source"
            );
        }
        assert!(!heap.has_retired_collection());
        assert_eq!(Arc::strong_count(&symbol), 1);
    }

    #[test]
    fn continuation_source_workspace_remains_charged_through_cancel_refusal_and_restart() {
        let mut heap = Heap::new(32, 8 << 20);
        let symbol = Arc::<str>::from("charged-cursor-owner");
        let root = heap
            .alloc(Object::Continuation(Arc::new(
                crate::vm::retirement::fixture(64, 4096, &symbol),
            )))
            .unwrap();
        heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
            .unwrap();
        for _ in 0..100 {
            heap.advance_collection(&[], 1, None).unwrap();
            if heap.collection.as_ref().unwrap().continuation.is_some() {
                break;
            }
        }
        heap.replace(&root, Object::Eof).unwrap();
        let base = heap.bytes;
        heap.discard_collection();
        // First drain any trace root page, then hand off without workspace.
        for _ in 0..8 {
            heap.retire_collection_slice(None).unwrap();
            if heap
                .collection
                .as_ref()
                .unwrap()
                .continuation
                .as_ref()
                .unwrap()
                .retirement_workspace_bytes()
                != 0
            {
                break;
            }
        }
        let workspace = heap
            .collection
            .as_ref()
            .unwrap()
            .continuation
            .as_ref()
            .unwrap()
            .retirement_workspace_bytes();
        assert!(workspace > 0);
        assert_eq!(heap.bytes, base + workspace);
        let token = crate::Cancellation::default();
        token.cancel();
        let count = Arc::strong_count(&symbol);
        assert_eq!(
            heap.retire_collection_slice(Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(Arc::strong_count(&symbol), count);
        heap.max_bytes = heap.bytes;
        let mut refused = false;
        for _ in 0..100 {
            if let Err(error) = heap.retire_collection_slice(None) {
                assert_eq!(error.kind, ErrorKind::Resource);
                refused = true;
                break;
            }
        }
        assert!(refused);
        let charged = heap.bytes;
        for _ in 0..3 {
            heap.discard_collection();
            assert_eq!(
                heap.begin_empty_collection(0, None).unwrap_err().kind,
                ErrorKind::State
            );
            assert_eq!(heap.bytes, charged);
        }
        heap.max_bytes = 8 << 20;
        for _ in 0..10000 {
            if !heap.has_retired_collection() {
                break;
            }
            heap.retire_collection_slice(None).unwrap();
        }
        assert!(!heap.has_retired_collection());
        assert_eq!(heap.bytes, base);
        assert_eq!(Arc::strong_count(&symbol), 1);
        heap.collect(vec![root.clone()]);
        assert!(heap.get(&root).is_ok());
    }
}

#[cfg(test)]
mod syntax_retirement_tests {
    use super::*;
    use crate::compiler::Datum;
    use crate::syntax::{Context, Plan, Template, Wrapped};
    use core::num::NonZeroUsize;
    use triomphe::Arc;
    #[test]
    fn syntax_retirement_heap_slots_keep_payload_and_charge_until_complete() {
        for plan in [false, true] {
            let mut vm = crate::Vm::default();
            let marker = Arc::<str>::from("slot-syntax");
            let wrapped = Wrapped {
                datum: Arc::new(Datum::Vector(
                    (0..4096)
                        .map(|_| Datum::Embedded(Value::Symbol(marker.clone().into())))
                        .collect(),
                    None,
                )),
                context: Arc::new(Context::default()),
            };
            let object = if plan {
                Object::SyntaxPlan(Arc::new(Plan::Template(Template::Constant(
                    alloc::boxed::Box::new(wrapped),
                ))))
            } else {
                Object::Syntax(Arc::new(wrapped))
            };
            vm.heap.alloc(object).unwrap();
            let mut released = false;
            for _ in 0..10000 {
                let _ = vm.collect_garbage_slice(NonZeroUsize::MIN).unwrap();
                if Arc::strong_count(&marker) < 4097 {
                    assert!(Arc::strong_count(&marker) > 1);
                    assert!(vm.heap.retiring_ref().is_some());
                    released = true;
                    break;
                }
            }
            assert!(released);
            vm.try_collect_garbage().unwrap();
            assert_eq!(Arc::strong_count(&marker), 1);
            assert!(vm.heap.retiring_ref().is_none());
            assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
        }
    }
}

#[cfg(feature = "test-support")]
mod syntax_probe {
    use super::*;
    use triomphe::Arc;

    pub struct SyntaxCursorProbe {
        heap: Heap,
        root: Value,
        symbol: Arc<str>,
    }
    impl SyntaxCursorProbe {
        /// 故障注入前建立夹具；之后游标是语法计划的最后所有者。
        pub fn new() -> Result<Self> {
            let mut probe = Self::tracing()?;
            probe.detach_source()?;
            Ok(probe)
        }
        /// 保留堆所有者，用于扫描future自身分配失败的验证。
        pub fn tracing() -> Result<Self> {
            let mut heap = Heap::new(32, 8 << 20);
            let symbol = Arc::<str>::from("syntax-source-probe");
            let source = Arc::new({
                use crate::compiler::Datum;
                use crate::syntax::{Context, Plan, Template, Wrapped};
                let mut datum = Datum::Vector(
                    (0..4096)
                        .map(|_| Datum::Embedded(Value::Symbol(symbol.clone().into())))
                        .collect(),
                    None,
                );
                for _ in 0..64 {
                    datum = Datum::Vector(alloc::vec![datum], None);
                }
                Plan::Template(Template::Constant(alloc::boxed::Box::new(Wrapped {
                    datum: Arc::new(datum),
                    context: Arc::new(Context::default()),
                })))
            });
            let root = heap.alloc(Object::SyntaxPlan(source.clone()))?;
            heap.begin_empty_collection(0, None)?;
            let mut roots = Worklist::new();
            roots.push(root.clone());
            heap.supply_collection_roots(&mut roots, &mut Worklist::new())?;
            for _ in 0..1000 {
                heap.advance_collection(&[], 1, None)?;
                if Arc::strong_count(&source) == 3 {
                    break;
                }
            }
            assert_eq!(
                Arc::strong_count(&source),
                3,
                "fixture must suspend its source trace"
            );
            drop(source);
            Ok(Self { heap, root, symbol })
        }
        pub fn detach_source(&mut self) -> Result<()> {
            self.heap.replace(&self.root, Object::Eof)
        }
        pub fn trace_slice(&mut self) -> Result<bool> {
            self.heap
                .advance_collection(&[], 1, None)
                .map(|p| p == CollectionProgress::Complete)
        }
        pub fn discard(&mut self) {
            self.heap.discard_collection();
        }
        pub fn step(&mut self) -> Result<bool> {
            self.heap.retire_collection_slice(None)?;
            Ok(!self.heap.has_retired_collection())
        }
        pub fn references(&self) -> usize {
            Arc::strong_count(&self.symbol)
        }
        pub fn heap_bytes(&self) -> usize {
            self.heap.bytes
        }
        pub fn recover(&mut self) -> Result<()> {
            for _ in 0..10000 {
                if self.step()? {
                    break;
                }
            }
            assert!(!self.heap.has_retired_collection());
            self.heap.begin_empty_collection(0, None)?;
            let mut roots = Worklist::new();
            roots.push(self.root.clone());
            self.heap
                .supply_collection_roots(&mut roots, &mut Worklist::new())?;
            for _ in 0..10000 {
                if self.heap.advance_collection(&[], 1, None)? == CollectionProgress::Complete {
                    break;
                }
            }
            self.heap.finish_collection()?;
            self.heap.get(&self.root)?;
            Ok(())
        }
    }
}
#[cfg(feature = "test-support")]
pub use syntax_probe::SyntaxCursorProbe;

#[cfg(test)]
mod environment_publication_tests {
    use super::*;
    use crate::libraries::{self, Binding, Imports, Phases};
    use alloc::{format, vec};
    use num_bigint::BigInt;
    use triomphe::Arc;
    fn wide_imports(width: usize) -> (libraries::SharedImports, Arc<Vec<BigInt>>) {
        let phases = Arc::new(vec![BigInt::from(7)]);
        let mut imports = Imports::new();
        for i in 0..width {
            imports
                .try_insert(
                    format!("v{i:05}"),
                    Binding {
                        canonical: format!("v{i:05}"),
                        syntax: false,
                        phases: Phases::Levels(phases.clone()),
                    },
                )
                .unwrap();
        }
        (libraries::share_imports(imports).unwrap(), phases)
    }
    #[test]
    fn environment_publication_gc_retires_unique_imports_in_bounded_steps() {
        let mut heap = Heap::new(100, 8 << 20);
        let (imports, phases) = wide_imports(4096);
        heap.alloc(Object::EvaluationEnvironment(imports)).unwrap();
        let charged = heap.bytes;
        heap.begin_collection(Worklist::new(), Worklist::new(), 0, None)
            .unwrap();
        let mut interrupted = false;
        let mut done = false;
        for _ in 0..10000 {
            let before = Arc::strong_count(&phases);
            let state = heap.advance_collection(&[], 1, None).unwrap();
            let remaining = Arc::strong_count(&phases);
            assert!(
                before - remaining <= 64,
                "released {} import bindings in one step",
                before - remaining
            );
            if remaining > 1 {
                let workspace = heap.retiring_ref().map_or(0, Retired::workspace_bytes);
                assert_eq!((heap.live, heap.bytes), (1, charged + workspace));
                if let Some(retired) = heap.retiring_ref() {
                    assert_eq!(heap.slots[retired.slot].bytes, charged);
                }
            }
            if !interrupted && (2..4097).contains(&remaining) {
                let token = crate::Cancellation::try_new().unwrap();
                token.cancel();
                assert_eq!(
                    heap.advance_collection(&[], 1, Some(&token))
                        .unwrap_err()
                        .kind,
                    ErrorKind::Cancelled
                );
                assert_eq!(Arc::strong_count(&phases), remaining);
                heap.discard_collection();
                heap.begin_collection(Worklist::new(), Worklist::new(), 0, None)
                    .unwrap();
                interrupted = true;
            }
            if state == CollectionProgress::Complete {
                done = true;
                break;
            }
        }
        assert!(done && interrupted);
        heap.finish_collection().unwrap();
        assert_eq!(Arc::strong_count(&phases), 1);
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }
    #[test]
    fn environment_publication_partial_compiled_heap_commits_remain_collectible_and_retryable() {
        for user_library in [false, true] {
            // A user library stages one initializer closure before publishing
            // the environment, lexical Env and dispatch closure.
            let publications = if user_library { 4 } else { 3 };
            for allowance in 0..=publications {
                let mut vm = crate::Vm::default();
                vm.add_library_source_named("retry-environment.sls", "(library (retry environment) (export next) (import (rnrs base)) (define n 40) (define (next) (set! n (+ n 1)) n))").unwrap();
                vm.enable_interaction().unwrap();
                vm.eval(if user_library {
                    "(define spec '(retry environment)) (define kept 42)"
                } else {
                    "(define spec '(rnrs base)) (define kept 42)"
                })
                .unwrap();
                let specification = vm.lookup(&vm.global, "spec").unwrap();
                vm.start("kept").unwrap();
                let before = vm.heap.live;
                let old_limit = vm.heap.max_objects;
                vm.heap.max_objects = before + allowance;
                let outcome =
                    crate::evaluation::call_retained(&mut vm, "environment", &[specification]);
                if allowance < publications {
                    assert_eq!(outcome.err().unwrap().kind, ErrorKind::Resource);
                } else {
                    assert!(matches!(
                        outcome.unwrap(),
                        crate::primitives::Action::Initialize(_, _)
                    ));
                }
                // Existing successful stages are heap-managed, not rolled
                // back as one transaction. They must remain collectible.
                assert_eq!(vm.heap.live, before + allowance);
                vm.heap.max_objects = old_limit;
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
                if user_library {
                    assert_eq!(
                        vm.eval("(eval '(next) (environment '(retry environment)))")
                            .unwrap()
                            .values,
                        ["41"]
                    );
                    assert_eq!(
                        vm.eval("(eval '(next) (environment '(retry environment)))")
                            .unwrap()
                            .values,
                        ["42"]
                    );
                } else {
                    assert_eq!(
                        vm.eval("(eval '(+ 20 22) (environment '(rnrs base)))")
                            .unwrap()
                            .values,
                        ["42"]
                    );
                }
            }
        }
    }
}

#[cfg(feature = "test-support")]
pub struct EnvironmentGcProbe {
    heap: Heap,
    phases: triomphe::Arc<Vec<num_bigint::BigInt>>,
    original_bytes: usize,
}
#[cfg(feature = "test-support")]
impl EnvironmentGcProbe {
    pub fn new() -> Result<Self> {
        let mut heap = Heap::new(100, 8 << 20);
        let (imports, phases) = crate::vm::environment_publication_probe::wide_imports(4096);
        heap.alloc(Object::EvaluationEnvironment(imports))?;
        let original_bytes = heap.bytes;
        heap.begin_empty_collection(0, None)?;
        for _ in 0..100 {
            heap.advance_collection(&[], 1, None)?;
            if heap.retiring_ref().is_some() {
                break;
            }
        }
        assert!(heap.retiring_ref().is_some());
        assert_eq!(triomphe::Arc::strong_count(&phases), 4097);
        Ok(Self {
            heap,
            phases,
            original_bytes,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        for _ in 0..10000 {
            let before = self.references();
            let state = self.heap.advance_collection(&[], 1, None)?;
            assert!(before - self.references() <= 64);
            if state == CollectionProgress::Complete {
                self.heap.finish_collection()?;
                return Ok(());
            }
        }
        panic!("bounded environment collection did not finish")
    }
    pub fn references(&self) -> usize {
        triomphe::Arc::strong_count(&self.phases)
    }
    pub fn retained_charge_is_exact(&self) -> bool {
        let Some(retired) = self.heap.retiring_ref() else {
            return false;
        };
        self.heap.live == 1
            && self.heap.slots[retired.slot].bytes == self.original_bytes
            && self.heap.bytes == self.original_bytes + retired.workspace_bytes()
    }
    pub fn recover(&mut self) -> Result<()> {
        self.heap.discard_collection();
        self.heap.begin_empty_collection(0, None)?;
        self.perform()?;
        assert_eq!(self.references(), 1);
        assert_eq!((self.heap.live, self.heap.bytes), (0, 0));
        Ok(())
    }
}
