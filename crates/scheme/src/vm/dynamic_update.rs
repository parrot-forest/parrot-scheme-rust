//! Bounded maintenance of the dynamic stack before invoking its next hook.
use super::dynamic_successor::{RetiredUpdate, Successor};
use super::{Continuation, Dynamic, DynamicKind, Vm, retirement::RetiredContinuation};
use crate::{Error, ErrorKind, Result};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
enum Removal {
    Search { id: u64, next: usize },
    ShiftOut { next: usize },
    RestoreLast { next: usize },
}
#[derive(Clone, Copy, Default)]
enum Replace {
    #[default]
    Charge,
    Count {
        next: usize,
        winds: usize,
    },
    Reserve {
        winds: usize,
        charged: bool,
    },
    Compact {
        read: usize,
        write: usize,
    },
    Trim {
        winds: usize,
    },
    Append {
        start: usize,
    },
    Reverse {
        left: usize,
        right: usize,
    },
}
#[derive(Default)]
pub(super) struct DynamicUpdate {
    removal: Option<Removal>,
    handlers: Option<Vec<Dynamic>>,
    replacement: Replace,
    successor: Option<Successor>,
}
impl DynamicUpdate {
    pub(super) fn handlers(&self) -> &[Dynamic] {
        self.handlers.as_deref().unwrap_or(&[])
    }
    pub(super) fn successor(&self) -> Option<&Successor> {
        self.successor.as_ref()
    }
    pub(super) fn into_retired(mut self) -> RetiredUpdate {
        RetiredUpdate::new(self.handlers.take(), self.successor.take())
    }
}
impl Drop for DynamicUpdate {
    fn drop(&mut self) {
        if let Some(dynamic) = self.handlers.take() {
            drop(RetiredContinuation::new(Continuation {
                frames: Vec::new(),
                dynamic,
                activation: 0,
            }));
        }
    }
}
impl Vm {
    pub(super) fn remove_dynamic(&mut self, id: u64) {
        // Preserve the constant-size ordinary HandlerExit fast path.
        if self
            .control
            .dynamic
            .last()
            .is_some_and(|context| context.id == id)
        {
            let context = self.control.dynamic.pop().unwrap();
            self.retire_removed_dynamic(context);
        } else if !self.control.dynamic.is_empty() {
            let next = self.control.dynamic.len();
            let update = self
                .control
                .dynamic_update
                .get_or_insert_with(DynamicUpdate::default);
            assert!(update.removal.is_none(), "one removal per dispatch");
            update.removal = Some(Removal::Search { id, next });
        }
    }
    // The caller already selected the context and needs its hook immediately.
    // Move it out in O(1), restoring the moved last element in bounded slices.
    pub(super) fn take_dynamic(&mut self, index: usize) -> Dynamic {
        let value = self.control.dynamic.swap_remove(index);
        if index < self.control.dynamic.len() {
            let update = self
                .control
                .dynamic_update
                .get_or_insert_with(DynamicUpdate::default);
            assert!(update.removal.is_none(), "one indexed removal per dispatch");
            update.removal = Some(Removal::RestoreLast { next: index });
        }
        value
    }
    pub(super) fn set_handlers(&mut self, handlers: Vec<Dynamic>) {
        let update = self
            .control
            .dynamic_update
            .get_or_insert_with(DynamicUpdate::default);
        assert!(
            update.handlers.is_none(),
            "one handler replacement per dispatch"
        );
        update.handlers = Some(handlers);
        update.replacement = Replace::Charge;
    }
    pub(super) fn advance_dynamic_update(&mut self) -> Result<bool> {
        self.invalidate_vm_collection();
        let Some(mut update) = self.control.dynamic_update.take() else {
            return Ok(true);
        };
        let mut result = self.advance_dynamic_update_inner(&mut update);
        if matches!(result, Ok(true)) {
            if let Some(successor) = &mut update.successor {
                result = self.commit_dynamic_successor(successor).map(|()| true);
            }
        }
        if !matches!(result, Ok(true)) {
            // Restore all input ownership before propagating an allocation or
            // budget failure. The normal VM error path then retires it by slice.
            self.control.dynamic_update = Some(update);
        }
        result
    }
    pub(super) fn set_handlers_then(&mut self, handlers: Vec<Dynamic>, successor: Successor) {
        self.set_handlers(handlers);
        let update = self.control.dynamic_update.as_mut().unwrap();
        assert!(
            update.successor.is_none(),
            "one post-update admission per dispatch"
        );
        update.successor = Some(successor);
    }
    fn advance_dynamic_update_inner(&mut self, update: &mut DynamicUpdate) -> Result<bool> {
        for _ in 0..64 {
            if let Some(removal) = update.removal {
                match removal {
                    Removal::Search { id, next: 0 } => {
                        let _ = id;
                        update.removal = None;
                    }
                    Removal::Search { id, next } => {
                        let next = next - 1;
                        update.removal = Some(if self.control.dynamic[next].id == id {
                            Removal::ShiftOut { next }
                        } else {
                            Removal::Search { id, next }
                        });
                    }
                    Removal::ShiftOut { next } if next + 1 == self.control.dynamic.len() => {
                        let context = self.control.dynamic.pop().unwrap();
                        update.removal = None;
                        self.retire_removed_dynamic(context);
                        return Ok(false);
                    }
                    Removal::RestoreLast { next } if next + 1 == self.control.dynamic.len() => {
                        update.removal = None;
                    }
                    Removal::ShiftOut { next } => {
                        self.control.dynamic.swap(next, next + 1);
                        update.removal = Some(Removal::ShiftOut { next: next + 1 });
                    }
                    Removal::RestoreLast { next } => {
                        self.control.dynamic.swap(next, next + 1);
                        update.removal = Some(Removal::RestoreLast { next: next + 1 });
                    }
                }
                continue;
            }
            let Some(handlers) = update.handlers.as_mut() else {
                return Ok(true);
            };
            match update.replacement {
                Replace::Charge => {
                    self.charge_work(
                        (self.control.dynamic.len() as u64).saturating_add(handlers.len() as u64),
                    )?;
                    update.replacement = Replace::Count { next: 0, winds: 0 };
                }
                Replace::Count { next, winds } => {
                    if next == self.control.dynamic.len() {
                        update.replacement = Replace::Reserve {
                            winds,
                            charged: false,
                        };
                    } else {
                        let winds = winds
                            + usize::from(matches!(
                                self.control.dynamic[next].kind,
                                DynamicKind::Wind { .. }
                            ));
                        update.replacement = Replace::Count {
                            next: next + 1,
                            winds,
                        };
                    }
                }
                Replace::Reserve { winds, charged } => {
                    let required = winds.checked_add(handlers.len()).ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Dynamic stack size overflow")
                    })?;
                    if !charged {
                        let growth = required.saturating_sub(self.control.dynamic.capacity());
                        if let Some(budget) = &self.heap.budget {
                            budget.allocate((growth as u64).saturating_mul(48))?;
                        }
                        update.replacement = Replace::Reserve {
                            winds,
                            charged: true,
                        };
                    }
                    let additional = required.saturating_sub(self.control.dynamic.len());
                    self.control
                        .dynamic
                        .try_reserve(additional)
                        .map_err(|_| Error::allocation_failed("Dynamic stack allocation failed"))?;
                    update.replacement = Replace::Compact { read: 0, write: 0 };
                }
                Replace::Compact { read, write } => {
                    if read == self.control.dynamic.len() {
                        update.replacement = Replace::Trim { winds: write };
                    } else if matches!(self.control.dynamic[read].kind, DynamicKind::Wind { .. }) {
                        self.control.dynamic.swap(read, write);
                        update.replacement = Replace::Compact {
                            read: read + 1,
                            write: write + 1,
                        };
                    } else {
                        update.replacement = Replace::Compact {
                            read: read + 1,
                            write,
                        };
                    }
                }
                Replace::Trim { winds } => {
                    if self.control.dynamic.len() == winds {
                        update.replacement = Replace::Append { start: winds };
                    } else {
                        // Only leaf Handler values remain in this suffix.
                        let context = self.control.dynamic.pop().unwrap();
                        debug_assert!(matches!(context.kind, DynamicKind::Handler(_)));
                        drop(context);
                    }
                }
                Replace::Append { start } => {
                    if let Some(handler) = handlers.pop() {
                        self.control.dynamic.push(handler);
                    } else {
                        update.replacement = Replace::Reverse {
                            left: start,
                            right: self.control.dynamic.len(),
                        };
                    }
                }
                Replace::Reverse { left, right } => {
                    if right.saturating_sub(left) <= 1 {
                        return Ok(true);
                    }
                    self.control.dynamic.swap(left, right - 1);
                    update.replacement = Replace::Reverse {
                        left: left + 1,
                        right: right - 1,
                    };
                }
            }
        }
        Ok(false)
    }
    pub(super) fn drain_dynamic_update(&mut self) -> Result<()> {
        while self.control.dynamic_update.is_some() {
            self.cancellation.check()?;
            self.advance_dynamic_update()?;
            self.drain_execution_retirement(None)?;
        }
        Ok(())
    }
}

#[cfg(any(feature = "test-support", all(test, feature = "std")))]
pub struct DynamicUpdateProbe {
    vm: Vm,
    incoming: Vec<Dynamic>,
    marker: triomphe::Arc<str>,
}
#[cfg(any(feature = "test-support", all(test, feature = "std")))]
impl DynamicUpdateProbe {
    pub fn new() -> Result<Self> {
        use crate::heap::Value;
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.drain_execution_retirement(None)?;
        let marker = triomphe::Arc::<str>::from("dynamic-update-refusal");
        vm.control.dynamic = (0..513)
            .map(|id| Dynamic {
                id,
                kind: if id == 0 {
                    DynamicKind::Wind {
                        before: Value::Boolean(false),
                        after: Value::Boolean(false),
                        handlers: (0..1024)
                            .map(|id| Dynamic {
                                id,
                                kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                            })
                            .collect(),
                    }
                } else {
                    DynamicKind::Handler(Value::Symbol(marker.clone().into()))
                },
            })
            .collect();
        let incoming = (10000..12048)
            .map(|id| Dynamic {
                id,
                kind: DynamicKind::Handler(Value::Boolean(true)),
            })
            .collect();
        vm.attach_budget(Some(crate::resources::ResourceBudget::new(
            crate::ResourceLimits::default(),
        )?));
        vm.running = true;
        Ok(Self {
            vm,
            incoming,
            marker,
        })
    }
    pub fn handoff(&mut self) {
        self.vm.remove_dynamic(0);
        self.vm.set_handlers(core::mem::take(&mut self.incoming));
    }
    pub fn advance(&mut self) -> Result<bool> {
        if self.vm.has_execution_retirement() {
            self.vm.advance_execution_retirement(None)?;
        } else if self.vm.control.dynamic_update.is_some() {
            self.vm.advance_dynamic_update()?;
        }
        Ok(!self.vm.has_execution_retirement() && self.vm.control.dynamic_update.is_none())
    }
    pub fn references(&self) -> usize {
        triomphe::Arc::strong_count(&self.marker)
    }
    pub fn usage(&self) -> crate::ResourceUsage {
        self.vm.resources()
    }
    pub fn ordered(&self) -> bool {
        self.vm
            .control
            .dynamic
            .iter()
            .map(|c| c.id)
            .eq(10000..12048)
    }
    #[cfg(all(test, feature = "std"))]
    fn marker(&self) -> triomphe::Arc<str> {
        self.marker.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Cancellation, ResourceLimits, RunState,
        heap::{Object, Value},
        resources::ResourceBudget,
    };
    use alloc::{string::ToString, vec};
    use triomphe::Arc;
    fn ready() -> Vm {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        vm.start("kept").unwrap();
        vm.drain_execution_retirement(None).unwrap();
        vm
    }
    fn handler(id: u64, value: Value) -> Dynamic {
        Dynamic {
            id,
            kind: DynamicKind::Handler(value),
        }
    }
    fn wind(id: u64) -> Dynamic {
        Dynamic {
            id,
            kind: DynamicKind::Wind {
                before: Value::Boolean(false),
                after: Value::Boolean(false),
                handlers: Vec::new(),
            },
        }
    }
    fn tick(vm: &mut Vm) -> Result<bool> {
        if vm.has_execution_retirement() {
            vm.advance_execution_retirement(None)?;
        } else if vm.control.dynamic_update.is_some() {
            vm.advance_dynamic_update()?;
        }
        Ok(!vm.has_execution_retirement() && vm.control.dynamic_update.is_none())
    }
    fn drain(vm: &mut Vm) -> usize {
        for n in 0..100000 {
            if tick(vm).unwrap() {
                return n + 1;
            }
        }
        panic!("dynamic update stalled")
    }
    #[test]
    fn dynamic_update_preserves_wind_and_new_handler_order_in_bounded_slices() {
        let mut vm = ready();
        let marker = Arc::<str>::from("old-handler");
        vm.control.dynamic = (0..4096)
            .map(|id| {
                if id % 257 == 0 {
                    wind(id)
                } else {
                    handler(id, Value::Symbol(marker.clone().into()))
                }
            })
            .collect();
        let winds: Vec<_> = vm
            .control
            .dynamic
            .iter()
            .filter(|c| matches!(c.kind, DynamicKind::Wind { .. }))
            .map(|c| c.id)
            .collect();
        let incoming = (10000..12048)
            .map(|id| handler(id, Value::Boolean(true)))
            .collect();
        let old_refs = Arc::strong_count(&marker);
        vm.set_handlers(incoming);
        assert_eq!(Arc::strong_count(&marker), old_refs);
        let instructions = vm.stats.instructions;
        let mut rounds = 0;
        loop {
            let before = Arc::strong_count(&marker);
            let done = tick(&mut vm).unwrap();
            assert!(before - Arc::strong_count(&marker) <= 64);
            assert_eq!(vm.stats.instructions, instructions);
            rounds += 1;
            if done {
                break;
            }
            assert!(rounds < 10000);
        }
        assert!(rounds > 4096 / 64);
        assert!(
            vm.control
                .dynamic
                .iter()
                .map(|c| c.id)
                .eq(winds.into_iter().chain(10000..12048))
        );
        assert_eq!(Arc::strong_count(&marker), 1);
    }
    #[test]
    fn dynamic_update_removal_search_rotation_and_indexed_take_preserve_order() {
        for selected in [0, 129, 2047, 4095, 9000] {
            let mut vm = ready();
            vm.control.dynamic = (0..4096).map(wind).collect();
            vm.remove_dynamic(selected);
            drain(&mut vm);
            assert!(
                vm.control
                    .dynamic
                    .iter()
                    .map(|c| c.id)
                    .eq((0..4096).filter(|id| *id != selected))
            );
        }
        let mut vm = ready();
        vm.control.dynamic = (0..4096).map(wind).collect();
        let selected = vm.take_dynamic(129);
        assert_eq!(selected.id, 129);
        assert_eq!(vm.control.dynamic[129].id, 4095);
        assert!(drain(&mut vm) > 50);
        assert!(
            vm.control
                .dynamic
                .iter()
                .map(|c| c.id)
                .eq((0..4096).filter(|id| *id != 129))
        );
    }
    #[test]
    fn dynamic_update_gc_keeps_pending_and_appended_handler_values_alive() {
        let mut vm = ready();
        let value = vm.heap.alloc(Object::String(vec!['g'], false)).unwrap();
        vm.control.dynamic = (0..512)
            .map(|id| handler(id, Value::Boolean(false)))
            .collect();
        vm.set_handlers(
            (10000..12048)
                .map(|id| handler(id, value.clone()))
                .collect(),
        );
        let mut rounds = 0;
        loop {
            vm.try_collect_garbage().unwrap();
            assert!(vm.heap.get(&value).is_ok());
            rounds += 1;
            if tick(&mut vm).unwrap() {
                break;
            }
            assert!(rounds < 1000);
        }
        assert!(rounds > 32);
        vm.retire_reset_control_values();
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&value).is_err());
    }
    #[test]
    fn dynamic_update_cancellation_and_budget_errors_retain_inputs_then_recover() {
        for mode in ["cancel", "work", "allocation"] {
            let mut vm = ready();
            let marker = Arc::<str>::from("pending-input");
            vm.control.dynamic = vec![wind(1)];
            vm.set_handlers(
                (10000..12048)
                    .map(|id| handler(id, Value::Symbol(marker.clone().into())))
                    .collect(),
            );
            if mode == "cancel" {
                vm.cancellation.cancel();
            } else {
                vm.attach_budget(Some(
                    ResourceBudget::new(ResourceLimits {
                        allocation_bytes: if mode == "allocation" { 1 } else { 1 << 20 },
                        source_bytes: 0,
                        snapshot_bytes: 0,
                        work_units: if mode == "work" { 1 } else { 1_000_000 },
                    })
                    .unwrap(),
                ));
            }
            let error = vm.run_slice(100).unwrap_err();
            assert_eq!(
                error.kind,
                if mode == "cancel" {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Resource
                }
            );
            assert_eq!(Arc::strong_count(&marker), 2049);
            assert!(vm.control.dynamic_update.is_none());
            assert!(vm.control.retirement().unwrap().retired_execution[0].is_some());
            vm.cancellation = Cancellation::try_new().unwrap();
            vm.attach_budget(None);
            vm.try_collect_garbage().unwrap();
            assert_eq!(Arc::strong_count(&marker), 1);
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn dynamic_update_blocks_pending_hook_without_consuming_scheme_instructions() {
        let mut vm = ready();
        vm.replace_frames(Vec::new());
        vm.control.pending = Some((Value::Primitive("values"), vec![Value::Boolean(true)]));
        vm.control.dynamic = (0..4096)
            .map(|id| handler(id, Value::Boolean(false)))
            .collect();
        vm.set_handlers(Vec::new());
        let instructions = vm.stats.instructions;
        vm.limits.instructions = instructions;
        while vm.control.dynamic_update.is_some() {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert!(vm.control.pending.is_some());
            assert_eq!(vm.stats.instructions, instructions);
        }
        vm.limits.instructions += 10000;
        loop {
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["#t"]);
                break;
            }
        }
    }
    #[test]
    fn dynamic_update_nested_expansion_completes_outer_maintenance_before_snapshot() {
        let mut vm = ready();
        vm.control.dynamic = vec![wind(1)];
        vm.set_handlers(
            (10000..10256)
                .map(|id| handler(id, Value::Boolean(true)))
                .collect(),
        );
        assert_eq!(
            vm.call_expansion(Value::Primitive("+"), vec![], 10000)
                .unwrap()
                .len(),
            1
        );
        assert!(vm.control.dynamic_update.is_none());
        assert!(
            vm.control
                .dynamic
                .iter()
                .map(|c| c.id)
                .eq(core::iter::once(1).chain(10000..10256))
        );
    }
    #[test]
    fn dynamic_update_reset_keeps_unpublished_inputs_until_retirement() {
        let mut vm = ready();
        let marker = Arc::<str>::from("reset-update");
        vm.set_handlers(
            (0..4096)
                .map(|id| handler(id, Value::Symbol(marker.clone().into())))
                .collect(),
        );
        vm.retire_reset_control_values();
        assert_eq!(Arc::strong_count(&marker), 4097);
        assert!(vm.control.dynamic_update.is_none());
        vm.drain_execution_retirement(None).unwrap();
        assert_eq!(Arc::strong_count(&marker), 1);
    }
    #[test]
    fn dynamic_update_repeated_continuations_keep_hook_and_handler_semantics() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define trail '()) (define saved #f)").unwrap();
        let code = "(with-exception-handler (lambda (c) (set! trail (cons 'caught trail)) (values 20 22)) (lambda () (dynamic-wind (lambda () (set! trail (cons 'in trail))) (lambda () (call/cc (lambda (k) (set! saved k))) (call-with-values (lambda () (raise-continuable 'request)) list)) (lambda () (set! trail (cons 'out trail))))))";
        vm.eval(code).unwrap();
        vm.eval("(saved #f)").unwrap();
        vm.eval("(saved #f)").unwrap();
        assert_eq!(
            vm.eval("(reverse trail)").unwrap().values,
            ["(in caught out in caught out in caught out)".to_string()]
        );
    }
    #[cfg(feature = "std")]
    #[test]
    fn dynamic_update_small_stack_drop_releases_partial_replacements() {
        for rounds in [0, 1, 16, 80, 150] {
            let mut probe = DynamicUpdateProbe::new().unwrap();
            let marker = probe.marker();
            let count = probe.references();
            probe.handoff();
            assert_eq!(probe.references(), count);
            std::thread::Builder::new()
                .stack_size(96 * 1024)
                .spawn(move || {
                    for _ in 0..rounds {
                        if probe.advance().unwrap() {
                            assert!(probe.ordered());
                            break;
                        }
                    }
                    let _ = probe.usage();
                    drop(probe);
                })
                .unwrap()
                .join()
                .unwrap();
            assert_eq!(Arc::strong_count(&marker), 1);
        }
    }
}

#[cfg(test)]
#[path = "dynamic_successor_tests.rs"]
mod successor_tests;
