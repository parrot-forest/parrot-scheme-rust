//! Error-path ownership transfer must also work when the allocator refuses.
use super::{Bundle, Continuation, Frame, Vm, control_state, retirement::RetiredContinuation};
use crate::{Cancellation, Result, heap::Value};

pub(super) const MAX_EXPANSION_DEPTH: usize = 4;
pub(super) type Slots = [Option<RetiredExecution>; MAX_EXPANSION_DEPTH + 1];

#[derive(Default)]
pub(super) struct RetiredExecution {
    native: Option<crate::native_work::PendingWork>,
    diagnostic: Option<Frame>,
    continuation: Option<Continuation>,
    pending: Option<(Value, Bundle)>,
    result: Option<Bundle>,
    update: Option<super::dynamic_successor::RetiredUpdate>,
    active: Option<RetiredContinuation>,
}
impl RetiredExecution {
    pub(super) fn diagnostic(frame: Option<Frame>) -> Self {
        Self {
            native: None,
            diagnostic: frame,
            continuation: None,
            pending: None,
            result: None,
            update: None,
            active: None,
        }
    }
    fn capture(&mut self, control: &mut control_state::State) {
        self.continuation = Some(Continuation {
            frames: core::mem::take(&mut control.frames),
            dynamic: core::mem::take(&mut control.dynamic),
            activation: 0,
        });
        self.pending = control.pending.take();
        control.pending_successor = false;
        self.result = control.result.take();
        self.update = control
            .dynamic_update
            .take()
            .map(super::dynamic_update::DynamicUpdate::into_retired);
        control.delivery_pending = false;
    }
    fn workspace_bytes(&self) -> usize {
        self.active
            .as_ref()
            .map_or(0, RetiredContinuation::workspace_bytes)
            + self
                .update
                .as_ref()
                .map_or(0, super::dynamic_successor::RetiredUpdate::workspace_bytes)
    }
    fn advance(&mut self, limit: usize) -> Result<bool> {
        if let Some(work) = &mut self.native {
            if work.retire_slice(64) {
                self.native = None;
            }
            return Ok(false);
        }
        if let Some(update) = &mut self.update {
            let other = self
                .active
                .as_ref()
                .map_or(0, RetiredContinuation::workspace_bytes);
            if update.advance(limit.saturating_sub(other))? {
                self.update = None;
            }
            return Ok(false);
        }
        if let Some(active) = &mut self.active {
            if active.advance(64, limit)? {
                self.active = None;
            }
            // Even completing a group consumes this scheduling unit.
            return Ok(false);
        }
        self.active = if let Some(frame) = self.diagnostic.take() {
            Some(RetiredContinuation::frame(frame))
        } else if let Some(value) = self.continuation.take() {
            Some(RetiredContinuation::new(value))
        } else if let Some((_procedure, values)) = self.pending.take() {
            Some(RetiredContinuation::values(values))
        } else {
            self.result.take().map(RetiredContinuation::values)
        };
        Ok(self.active.is_none())
    }
}
impl Drop for RetiredExecution {
    fn drop(&mut self) {
        if let Some(frame) = self.diagnostic.take() {
            drop(RetiredContinuation::frame(frame));
        }
        // Continuation and the active walker already have nonrecursive Drop;
        // pending/result contain only fixed-depth Value storage.
    }
}

impl Vm {
    pub(super) fn has_execution_retirement(&self) -> bool {
        !self.control.import_buffers.is_empty()
            || self.control.retirement().is_some_and(|r| !r.is_empty())
    }
    pub(super) fn has_native_retirement(&self) -> bool {
        self.control
            .retirement()
            .is_some_and(|r| r.retired_native.iter().any(Option::is_some))
    }
    pub(super) fn retire_completed_native(&mut self, work: crate::native_work::PendingWork) {
        let depth = self.control.activations.len();
        let slot = &mut self.control.retirement_mut().retired_native[depth];
        assert!(
            slot.is_none(),
            "native retirement admission was not drained"
        );
        *slot = Some(work);
    }
    pub(super) fn advance_native_retirement(&mut self) {
        if let Some(r) = self.control.retirement.as_deref_mut()
            && let Some(slot) = r.retired_native.iter_mut().find(|s| s.is_some())
            && slot.as_mut().unwrap().retire_slice(64)
        {
            *slot = None;
        }
    }
    pub(super) fn retire_error_execution(&mut self, mut retired: RetiredExecution) {
        let depth = self.control.activations.len();
        // Each same-depth admission drains older retirement first. Maintenance
        // failure while unwinding can only occupy a previously unused outer slot.
        assert!(
            self.control
                .retirement()
                .is_none_or(|r| r.retired_execution[depth].is_none()),
            "execution retirement slot still occupied"
        );
        self.discard_vm_collection();
        self.finishing = false;
        retired.native = self.native_work.take();
        retired.capture(&mut self.control);
        self.operand_values = 0;
        self.control.retirement_mut().retired_execution[depth] = Some(retired);
    }
    /// Returns true when all execution payloads are gone. It never traces or
    /// dereferences the retired Values; the heap collector runs afterwards.
    pub(super) fn advance_execution_retirement(
        &mut self,
        token: Option<&Cancellation>,
    ) -> Result<bool> {
        if let Some(token) = token {
            token.check()?;
        }
        if self.has_debug_retirement() {
            self.advance_debug_retirement();
            let done = !self.has_execution_retirement();
            if done && self.shared.is_some() {
                self.control.release_empty_retirement();
            }
            return Ok(done);
        }
        if self.has_native_retirement() {
            self.advance_native_retirement();
            let done = !self.has_execution_retirement();
            if done && self.shared.is_some() {
                self.control.release_empty_retirement();
            }
            return Ok(done);
        }
        if self.has_reset_retirement() {
            self.advance_reset_retirement(token)?;
            let done = !self.has_execution_retirement();
            if done && self.shared.is_some() {
                self.control.release_empty_retirement();
            }
            return Ok(done);
        }
        if self.has_admission_retirement() {
            self.advance_admission_retirement(token)?;
            let done = !self.has_execution_retirement();
            if done && self.shared.is_some() {
                self.control.release_empty_retirement();
            }
            return Ok(done);
        }
        let Some(index) = self
            .control
            .retirement()
            .and_then(|r| r.retired_execution.iter().position(Option::is_some))
        else {
            if self.shared.is_some() {
                self.control.release_empty_retirement();
            }
            return Ok(true);
        };
        let retired = self.control.retirement_mut().retired_execution[index]
            .as_mut()
            .unwrap();
        let before = retired.workspace_bytes();
        let limit = self.heap.retirement_workspace_limit(before);
        let result = retired.advance(limit);
        self.heap
            .update_retirement_workspace(before, retired.workspace_bytes());
        if result? {
            self.control.retirement_mut().retired_execution[index] = None;
        }
        let done = !self.has_execution_retirement();
        if done && self.shared.is_some() {
            self.control.release_empty_retirement();
        }
        Ok(done)
    }
    pub(super) fn drain_execution_retirement(
        &mut self,
        token: Option<&Cancellation>,
    ) -> Result<()> {
        while !self.advance_execution_retirement(token)? {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Frame, Vm};
    use crate::heap::Value;
    use alloc::vec;
    use triomphe::Arc;
    #[test]
    fn error_return_keeps_wide_execution_payload_for_sliced_retirement() {
        for cancel in [false, true] {
            let mut vm = Vm::new(crate::Limits {
                heap_bytes: 8 << 20,
                ..Default::default()
            })
            .unwrap();
            vm.enable_interaction().unwrap();
            vm.start("42").unwrap();
            let symbol: Arc<str> = Arc::from("error-retirement");
            vm.replace_frames(vec![Frame::Preserve(vec![
                Value::Symbol(
                    symbol.clone().into()
                );
                4096
            ])]);
            if cancel {
                vm.cancel();
            } else {
                vm.limits.instructions = 0;
            }
            vm.run_slice(1).unwrap_err();
            assert!(!vm.is_running());
            assert_eq!(
                Arc::strong_count(&symbol),
                4097,
                "error synchronously dropped the payload"
            );
        }
    }
}

#[cfg(test)]
mod contracts {
    use super::super::{Dynamic, DynamicKind};
    use super::*;
    use crate::{ErrorKind, RunState, heap::Object};
    use alloc::vec;
    use core::num::NonZeroUsize;
    use triomphe::Arc;

    fn failed() -> (Vm, Arc<str>) {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 8 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        vm.start("kept").unwrap();
        let symbol: Arc<str> = Arc::from("all-groups");
        let value = || Value::Symbol(symbol.clone().into());
        vm.replace_frames(vec![Frame::Preserve(vec![value(); 1024])]);
        vm.control.dynamic = vec![
            Dynamic {
                id: 0,
                kind: DynamicKind::Wind {
                    before: value(),
                    after: value(),
                    handlers: vec![]
                }
            };
            512
        ];
        vm.control.diagnostic_frame = Some(Frame::Preserve(vec![value(); 512]));
        vm.control.pending = Some((value(), vec![value(); 512]));
        vm.control.result = Some(vec![value(); 512]);
        vm.cancel();
        vm.run_slice(1).unwrap_err();
        (vm, symbol)
    }
    fn drain(vm: &mut Vm) {
        for _ in 0..100_000 {
            if vm
                .collect_garbage_slice(NonZeroUsize::MIN)
                .unwrap()
                .is_ready()
            {
                return;
            }
        }
        panic!("maintenance stalled");
    }
    fn fill(vm: &mut Vm) -> Value {
        let size = vm.limits.heap_bytes - vm.heap.bytes - core::mem::size_of::<Object>();
        vm.heap
            .alloc(Object::Bytevector(vec![0; size], true))
            .unwrap()
    }
    fn unfill(vm: &mut Vm, value: &Value) {
        vm.heap
            .replace(value, Object::Bytevector(vec![], true))
            .unwrap();
    }

    #[test]
    fn all_error_groups_are_invisible_to_execution_and_retire_in_bounded_units() {
        let (mut vm, symbol) = failed();
        assert!(vm.control.frames.is_empty() && vm.control.dynamic.is_empty());
        assert!(vm.control.diagnostic_frame.is_none());
        assert!(vm.control.pending.is_none() && vm.control.result.is_none());
        assert_eq!(Arc::strong_count(&symbol), 3586);
        let instructions = vm.statistics().instructions;
        let mut rounds = 0;
        while vm.has_execution_retirement() {
            let before = Arc::strong_count(&symbol);
            assert!(
                vm.collect_garbage_slice(NonZeroUsize::MIN)
                    .unwrap()
                    .is_pending()
            );
            assert!(before - Arc::strong_count(&symbol) <= 256);
            assert_eq!(vm.statistics().instructions, instructions);
            rounds += 1;
            assert!(rounds < 10000);
        }
        assert!(rounds > 40);
        assert_eq!(Arc::strong_count(&symbol), 1);
        drain(&mut vm);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }

    #[test]
    fn failed_root_admission_preserves_retirement_and_can_retry() {
        let (mut vm, symbol) = failed();
        let bytes = fill(&mut vm);
        let count = Arc::strong_count(&symbol);
        for _ in 0..3 {
            assert_eq!(
                vm.start_call(Value::Primitive("+"), vec![])
                    .unwrap_err()
                    .kind,
                ErrorKind::Resource
            );
            assert!(!vm.is_running());
            assert!(vm.has_execution_retirement());
            assert_eq!(Arc::strong_count(&symbol), count - 512); // diagnostic flat values need no links
        }
        unfill(&mut vm, &bytes);
        vm.start_call(Value::Primitive("+"), vec![]).unwrap();
        assert!(!vm.has_execution_retirement());
        let mut done = false;
        for _ in 0..100_000 {
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["0"]);
                done = true;
                break;
            }
        }
        assert!(done);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }

    #[test]
    fn nested_failure_retains_inner_payload_and_restores_outer_execution() {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 8 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm.start("(+ 20 22)").unwrap();
        let frames = vm.control.frames.as_ptr();
        let symbol: Arc<str> = Arc::from("outer-dynamic");
        vm.control.dynamic = vec![
            Dynamic {
                id: 0,
                kind: DynamicKind::Wind {
                    before: Value::Symbol(symbol.clone().into()),
                    after: Value::Symbol(symbol.clone().into()),
                    handlers: vec![]
                }
            };
            128
        ];
        for _ in 0..3 {
            vm.call_expansion(Value::Boolean(false), vec![], 10000)
                .unwrap_err();
            assert!(vm.running && vm.control.activations.is_empty());
            assert_eq!(vm.control.frames.as_ptr(), frames);
            assert_eq!(vm.control.dynamic.len(), 128);
            assert!(vm.control.retirement().unwrap().retired_execution[1].is_some());
            assert!(vm.control.retirement().unwrap().retired_execution[0].is_none());
            assert_eq!(Arc::strong_count(&symbol), 513);
        }
        // A maintenance refusal in the restored outer execution must occupy a
        // second slot instead of replacing the still-owned inner payload.
        let bytes = fill(&mut vm);
        let failure = loop {
            match vm.run_slice(1) {
                Ok(RunState::Yielded) => {}
                Err(error) => break error,
                _ => panic!("outer resumed before retirement finished"),
            }
        };
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert!(
            vm.control.retirement().unwrap().retired_execution[0].is_some()
                && vm.control.retirement().unwrap().retired_execution[1].is_some()
        );
        assert_eq!(Arc::strong_count(&symbol), 513);
        assert!(!vm.running);
        unfill(&mut vm, &bytes);
        drain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    #[test]
    fn nested_admission_refusal_preserves_the_live_outer_frames() {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 8 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.start("(+ 20 22)").unwrap();
        let ptr = vm.control.frames.as_ptr();
        vm.call_expansion(Value::Boolean(false), vec![], 10000)
            .unwrap_err();
        let bytes = fill(&mut vm);
        for _ in 0..3 {
            assert_eq!(
                vm.call_expansion(Value::Boolean(false), vec![], 10000)
                    .unwrap_err()
                    .kind,
                ErrorKind::Resource
            );
            assert!(vm.running && vm.control.activations.is_empty());
            assert_eq!(vm.control.frames.as_ptr(), ptr);
            assert!(vm.control.retirement().unwrap().retired_execution[1].is_some());
        }
        unfill(&mut vm, &bytes);
        let mut complete = false;
        for _ in 0..100_000 {
            if let RunState::Complete(value) = vm.run_slice(1).unwrap() {
                assert_eq!(value.values, ["42"]);
                complete = true;
                break;
            }
        }
        assert!(complete);
    }

    #[test]
    fn failed_read_admission_does_not_publish_source_or_replace_retired_payload() {
        let (mut vm, symbol) = failed();
        let bytes = fill(&mut vm);
        for _ in 0..3 {
            let mut submission = vm
                .prepare_named("blocked.ss", "(define unpublished 7)")
                .unwrap();
            loop {
                match submission.read_slice(NonZeroUsize::MIN) {
                    Ok(progress) => assert!(progress.is_pending()),
                    Err(error) => {
                        assert_eq!(error.kind, ErrorKind::Resource);
                        break;
                    }
                }
            }
            drop(submission);
            assert!(vm.has_execution_retirement());
            assert!(!vm.running);
            assert!(Arc::strong_count(&symbol) > 1);
        }
        unfill(&mut vm, &bytes);
        drain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        assert_eq!(vm.eval("unpublished").unwrap_err().kind, ErrorKind::Compile);
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use crate::ErrorKind;
    use alloc::vec;
    #[test]
    fn expansion_identity_exhaustion_preserves_the_live_outer_execution() {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 8 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.start("42").unwrap();
        let frames = vm.control.frames.as_ptr();
        vm.activation_serial = u64::MAX;
        assert_eq!(
            vm.call_expansion(Value::Boolean(false), vec![], 1000)
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        assert_eq!(vm.control.frames.as_ptr(), frames);
        assert!(vm.running && vm.control.activations.is_empty());
        assert_eq!(vm.activation, 0);
    }
}

#[cfg(test)]
mod native_retirement_tests {
    use super::*;
    use crate::{ErrorKind, RunState, primitives::Action};
    use alloc::vec;
    use core::num::NonZeroUsize;
    use triomphe::Arc;

    fn running() -> Vm {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        vm.start("42").unwrap();
        vm
    }
    fn wide(vm: &mut Vm, name: &'static str, symbol: &Arc<str>) {
        let Action::Work(work) =
            crate::primitives::call(vm, name, vec![Value::Symbol(symbol.clone().into()); 4096])
                .unwrap()
        else {
            panic!("missing work");
        };
        vm.native_work = Some(work);
    }
    fn maintain(vm: &mut Vm) {
        for _ in 0..100_000 {
            if vm
                .collect_garbage_slice(NonZeroUsize::MIN)
                .unwrap()
                .is_ready()
            {
                return;
            }
        }
        panic!("retirement stalled");
    }
    #[test]
    fn native_nested_failures_preserve_outer_frames_and_both_retirement_depths() {
        let mut vm = running();
        let frames = vm.control.frames.as_ptr();
        let symbol = Arc::<str>::from("nested-native");
        for _ in 0..3 {
            let error = vm
                .call_expansion(
                    Value::Primitive("="),
                    vec![Value::Symbol(symbol.clone().into()); 4096],
                    10000,
                )
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Assertion);
            assert!(vm.is_running() && vm.control.activations.is_empty());
            assert_eq!(vm.control.frames.as_ptr(), frames);
            assert!(vm.control.retirement().unwrap().retired_native[1].is_some());
            assert_eq!(Arc::strong_count(&symbol), 4097);
        }
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(vm.control.retirement().unwrap().retired_execution[0].is_some());
        assert!(vm.control.retirement().unwrap().retired_execution[1].is_some());
        assert!(vm.control.retirement().unwrap().retired_native[1].is_some());
        maintain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn native_cancel_and_advance_error_keep_wide_ownership_until_maintenance() {
        for cancelled in [false, true] {
            let mut vm = running();
            let symbol = Arc::<str>::from("retired-native");
            wide(&mut vm, "=", &symbol);
            if cancelled {
                vm.cancel();
            }
            let error = vm.run_slice(1).unwrap_err();
            assert_eq!(
                error.kind,
                if cancelled {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Assertion
                }
            );
            assert_eq!(Arc::strong_count(&symbol), 4097);
            assert!(vm.native_work.is_none() && !vm.is_running());
            let instructions = vm.statistics().instructions;
            let mut released = 0;
            while vm.has_execution_retirement() {
                let before = Arc::strong_count(&symbol);
                assert!(
                    vm.collect_garbage_slice(NonZeroUsize::MIN)
                        .unwrap()
                        .is_pending()
                );
                let delta = before - Arc::strong_count(&symbol);
                assert!(
                    delta <= 64,
                    "released {delta} references in one maintenance unit"
                );
                released += delta;
            }
            assert_eq!(released, 4096);
            assert_eq!(instructions, vm.statistics().instructions);
            maintain(&mut vm);
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn native_success_retires_leftover_arguments_before_delivering_completion() {
        let mut vm = running();
        let symbol = Arc::<str>::from("same-symbol");
        wide(&mut vm, "symbol=?", &symbol);
        vm.replace_frames(vec![]);
        for _ in 0..20_000 {
            vm.run_slice(1).unwrap();
            if vm.has_native_retirement() {
                break;
            }
        }
        assert!(vm.has_native_retirement());
        assert_eq!(Arc::strong_count(&symbol), 4097);
        let instructions = vm.statistics().instructions;
        let mut slices = 0;
        while vm.has_native_retirement() {
            let before = Arc::strong_count(&symbol);
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert!(before - Arc::strong_count(&symbol) <= 64);
            slices += 1;
        }
        assert!(slices >= 64);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.statistics().instructions, instructions);
        loop {
            if let RunState::Complete(result) = vm.run_slice(1000).unwrap() {
                assert_eq!(result.values, ["#t"]);
                break;
            }
        }
    }
    #[test]
    fn native_successor_and_completed_work_survive_cancellation_together() {
        let mut vm = running();
        vm.cancel();
        vm.run_slice(1).unwrap_err();
        vm.start("(apply string (vector->list (make-vector 4096 #\\a)))")
            .unwrap();
        for _ in 0..20_000 {
            vm.run_slice(1).unwrap();
            if vm.has_native_retirement()
                && matches!(&vm.control.pending, Some((Value::Primitive("string"), args)) if args.len() == 4096)
            {
                break;
            }
        }
        assert!(vm.has_native_retirement());
        assert!(vm.control.pending_successor);
        assert!(
            vm.native_work.is_none(),
            "successor waits for the old retirement slot"
        );
        assert!(
            matches!(&vm.control.pending, Some((Value::Primitive("string"), args)) if args.len() == 4096)
        );
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(vm.control.retirement().unwrap().retired_native[0].is_some());
        assert!(matches!(
            &vm.control.retirement().unwrap().retired_execution[0].as_ref().unwrap().pending,
            Some((Value::Primitive("string"), args)) if args.len() == 4096
        ));
        maintain(&mut vm);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn native_catchable_error_drains_before_handler_without_reexecuting_work() {
        let mut vm = Vm::default();
        vm.eval("(define seen 0) (define xs (vector->list (make-vector 1024 'wrong)))")
            .unwrap();
        vm.start("(guard (e (else (set! seen (+ seen 1)) 42)) (apply = xs))")
            .unwrap();
        let mut saw_retirement = false;
        for _ in 0..50_000 {
            match vm.run_slice(1).unwrap() {
                RunState::Complete(result) => {
                    assert_eq!(result.values, ["42"]);
                    break;
                }
                RunState::Yielded => saw_retirement |= vm.has_native_retirement(),
                #[cfg(feature = "std")]
                _ => panic!("unexpected host wait"),
            }
        }
        assert!(saw_retirement && !vm.is_running());
        assert_eq!(vm.eval("seen").unwrap().values, ["1"]);
    }
    #[test]
    fn native_wide_operations_cancel_and_recover_at_multiple_resume_positions() {
        let setup = "(define xs (vector->list (make-vector 1024 7)))
            (define chars (vector->list (make-vector 1024 #\\a)))
            (define text (make-string 1024 #\\a))
            (define texts (vector->list (make-vector 128 text)))
            (define a (make-vector 1024 (cons 1 2)))
            (define b (make-vector 1024 (cons 1 2)))";
        let cases = [
            ("append", "(append xs xs)"),
            ("apply", "(apply list xs)"),
            ("list->vector", "(list->vector xs)"),
            ("=", "(apply = xs)"),
            ("max", "(apply max xs)"),
            ("string=?", "(apply string=? texts)"),
            ("char=?", "(apply char=? chars)"),
            ("boolean=?", "(apply boolean=? (map (lambda (x) #t) xs))"),
            ("equal?", "(equal? a b)"),
            ("member", "(member a (list b))"),
            ("error", "(apply error #f text xs)"),
            ("string", "(apply string chars)"),
            ("string-append", "(apply string-append texts)"),
            ("make-vector", "(make-vector 4096 'x)"),
        ];
        for (name, program) in cases {
            for advances in [0, 1] {
                let mut vm = Vm::default();
                vm.eval(setup).unwrap();
                vm.start(program).unwrap();
                for _ in 0..200_000 {
                    if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
                        break;
                    }
                    vm.run_slice(1).unwrap();
                }
                assert!(
                    vm.native_work.as_ref().is_some_and(|w| w.name() == name),
                    "{name}"
                );
                for _ in 0..advances {
                    vm.run_slice(1).unwrap();
                }
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                maintain(&mut vm);
                assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
            }
        }
    }
}
