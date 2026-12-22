//! One VM-owned collection plan; all root observations remain valid through sweep.
use super::Vm;
use super::code_gc::CodeSweepProgress;
use crate::gc_work::{RootPage, TraceSink, Worklist};
use crate::heap::{CollectionProgress, Value};
use crate::values::{RootCursor, RootTraceStep};
use crate::{Cancellation, Error, ErrorKind, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Retired,
    FreeSlots,
    Fixed,
    Native,
    Host,
    Files,
    Control,
    Heap,
    Code,
    Done,
}
pub(super) struct Plan {
    phase: Phase,
    roots: Worklist<Value>,
    code: Worklist<usize>,
    fixed: usize,
    native: usize,
    host: RootCursor,
}
impl Plan {
    fn unchanged(&self, vm: &Vm) -> bool {
        !vm.collection_dirty
            && !vm.code_sweep_dirty
            && vm.heap.collection_unchanged()
            && vm.control.trace_valid()
            && vm.files.root_trace_valid()
            && vm.roots.trace_valid(&self.host)
    }
    fn advance(&mut self, vm: &mut Vm, token: Option<&Cancellation>) -> Result<CollectionProgress> {
        if let Some(token) = token {
            token.check()?;
        }
        if !self.unchanged(vm) {
            return Ok(CollectionProgress::Invalidated);
        }
        self.roots.check()?;
        self.code.check()?;
        match self.phase {
            Phase::Retired => {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "No VM collection is active",
                ));
            }
            Phase::FreeSlots => {
                if vm.free_functions.prepare_step(vm.functions.len()) {
                    self.phase = Phase::Fixed;
                }
            }
            Phase::Fixed => {
                let mut page = RootPage::new(&mut self.roots, self.fixed, 64);
                page.push(vm.global.clone());
                page.push(vm.standard.clone());
                page.push(vm.eof.clone());
                page.push(vm.native_transcoder.clone());
                if let Some(input) = &vm.interaction_input {
                    page.push(input.port.clone());
                }
                page.slice(&vm.codecs);
                page.slice(&vm.current_ports);
                page.slice(&vm.standard_ports);
                let mut next = self.fixed;
                let complete = page.finish(&mut next);
                self.roots.check()?;
                self.fixed = next;
                if complete {
                    self.phase = Phase::Native;
                }
            }
            Phase::Native => {
                if let Some(work) = &vm.native_work {
                    if work.roots_step(&mut self.native, &mut self.roots, 64, token)? {
                        self.phase = Phase::Host;
                    }
                } else {
                    self.phase = Phase::Host;
                }
            }
            Phase::Host => match vm
                .roots
                .trace_step(&mut self.host, &mut self.roots, 64, token)?
            {
                RootTraceStep::Complete => self.phase = Phase::Files,
                RootTraceStep::Pending => {}
                RootTraceStep::Invalidated => return Ok(CollectionProgress::Invalidated),
            },
            Phase::Files => {
                if vm.files.advance_roots(&mut self.roots, token)? {
                    self.phase = Phase::Control;
                }
            }
            Phase::Control => {
                if vm.control.advance(&mut self.roots, &mut self.code, token)? {
                    vm.heap
                        .supply_collection_roots(&mut self.roots, &mut self.code)?;
                    self.phase = Phase::Heap;
                }
            }
            Phase::Heap => match vm.heap.advance_collection(&vm.functions, 1, token)? {
                CollectionProgress::Pending => {}
                CollectionProgress::Invalidated => return Ok(CollectionProgress::Invalidated),
                CollectionProgress::Complete => {
                    let live = vm.heap.finish_collection()?;
                    vm.begin_code_sweep(live)?;
                    self.phase = Phase::Code;
                }
            },
            Phase::Code => match vm.advance_code_sweep(token)? {
                CodeSweepProgress::Pending => {}
                CodeSweepProgress::Invalidated => return Ok(CollectionProgress::Invalidated),
                CodeSweepProgress::Complete => {
                    self.phase = Phase::Done;
                    return Ok(CollectionProgress::Complete);
                }
            },
            Phase::Done => return Ok(CollectionProgress::Complete),
        }
        self.roots.check()?;
        self.code.check()?;
        Ok(CollectionProgress::Pending)
    }
}
impl Vm {
    /// Fixed root changes and mutator execution must invalidate the shared plan.
    /// Heap writes, root publication, control/table writes and files additionally
    /// maintain independent barriers, observed from root enumeration onward.
    pub(crate) fn invalidate_vm_collection(&mut self) {
        self.collection_dirty = true;
    }
    pub(super) fn discard_vm_collection(&mut self) {
        if let Some(plan) = self.collection.as_mut() {
            if plan.roots.is_empty() {
                self.collection = None;
            } else {
                // Keep the existing owner as a cleanup cursor. Repeated
                // discards cannot replace it, and no new scan starts until
                // its root values have been released in bounded pages.
                plan.phase = Phase::Retired;
            }
        }
        self.heap.discard_collection();
        self.code_sweep = None;
        self.control.discard();
        self.files.discard_root_trace();
    }
    pub(super) fn begin_vm_collection(&mut self, token: Option<&Cancellation>) -> Result<()> {
        self.discard_vm_collection();
        let result = (|| {
            if let Some(token) = token {
                token.check()?;
            }
            if self.collection.is_some() || self.heap.has_retired_collection() {
                return Ok(());
            }
            let host = self.roots.trace_cursor();
            self.control.begin()?;
            self.files.begin_root_trace();
            // Start observing heap writes before any root page is read. The
            // root queues are supplied only once; marking must not reset dirty.
            self.heap
                .begin_empty_collection(self.functions.len(), token)?;
            self.free_functions.reserve(self.functions.len())?;
            self.collection_dirty = false;
            self.code_sweep_dirty = false;
            let plan =
                <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(Plan {
                phase: Phase::FreeSlots,
                roots: Worklist::new(),
                code: Worklist::new(),
                fixed: 0,
                native: 0,
                host,
            })
            .map_err(|_| Error::allocation_failed("VM collection plan allocation failed"))?;
            self.collection = Some(plan);
            Ok(())
        })();
        if result.is_err() {
            self.discard_vm_collection();
        }
        result
    }
    pub(super) fn advance_vm_collection(
        &mut self,
        token: Option<&Cancellation>,
    ) -> Result<CollectionProgress> {
        if self
            .collection
            .as_ref()
            .is_some_and(|p| p.phase == Phase::Retired)
        {
            return Err(Error::try_message(
                ErrorKind::State,
                "No VM collection is active",
            ));
        }
        let mut plan = self
            .collection
            .take()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "No VM collection is active"))?;
        let result = plan.advance(self, token);
        // Restore ownership before interpreting errors/invalidations; otherwise
        // the local plan would synchronously drop every queued root on return.
        self.collection = Some(plan);
        if !(matches!(result, Ok(CollectionProgress::Pending))
            || self.finishing && matches!(result, Ok(CollectionProgress::Complete)))
        {
            self.discard_vm_collection();
        }
        if matches!(result, Ok(CollectionProgress::Complete)) {
            self.deferred_collection = false;
            self.stats.collections = self.heap.collections;
            self.stats.heap_objects = self.heap.live;
            self.stats.heap_bytes = self.heap.bytes;
            self.since_gc = 0;
            self.gc_objects = self
                .heap
                .live
                .saturating_add((self.heap.live / 2).max(64))
                .min(self.limits.heap_objects);
            self.gc_bytes = self
                .heap
                .bytes
                .saturating_add((self.heap.bytes / 2).max(4096))
                .min(self.limits.heap_bytes);
        }
        result
    }
    pub(super) fn poll_vm_collection(&mut self, token: Option<&Cancellation>) -> Result<bool> {
        if self.has_execution_retirement() {
            self.advance_execution_retirement(token)?;
            return Ok(false);
        }
        if self
            .collection
            .as_ref()
            .is_some_and(|p| p.phase == Phase::Retired)
        {
            if let Some(token) = token {
                token.check()?;
            }
            if self.collection.as_mut().unwrap().roots.retire_slice(64) {
                self.collection = None;
            }
            // Finishing a cleanup page does not start another trace this slice.
            return Ok(false);
        }
        if self.heap.has_retired_collection() {
            self.heap.retire_collection_slice(token)?;
            // A cleanup slice never starts the next scan or executes Scheme.
            return Ok(false);
        }
        if self.collection.is_none() {
            self.begin_vm_collection(token)?;
        }
        match self.advance_vm_collection(token)? {
            CollectionProgress::Complete => Ok(true),
            CollectionProgress::Pending => Ok(false),
            CollectionProgress::Invalidated => {
                self.begin_vm_collection(token)?;
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Function;
    use crate::{DebugTrace, HostIo, HostIoResult, HostStream, Number, RunState};
    use alloc::{string::String, sync::Arc, vec, vec::Vec};
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct EmptyIo(AtomicUsize);
    impl HostIo for EmptyIo {
        fn read(&self, _: &mut [u8]) -> HostIoResult<usize> {
            Ok(0)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, _: HostStream) -> HostIoResult<()> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }
    fn setup() -> Vm {
        let mut vm = Vm::new(Default::default()).unwrap();
        vm.set_host_io(Some(Arc::new(EmptyIo(AtomicUsize::new(0)))))
            .unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept (vector 7))").unwrap();
        vm.start("(vector-ref kept 0)").unwrap();
        vm
    }
    fn drain(vm: &mut Vm) -> crate::Evaluation {
        for _ in 0..100_000 {
            match vm.run_slice(1).unwrap() {
                RunState::Yielded => {}
                RunState::Complete(result) => return result,
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected host wait"),
            }
        }
        panic!("collection did not finish");
    }
    fn until(vm: &mut Vm, phase: Phase) {
        for _ in 0..100_000 {
            if vm
                .collection
                .as_ref()
                .is_some_and(|plan| plan.phase == phase)
            {
                return;
            }
            assert!(
                vm.collect_garbage_slice(core::num::NonZeroUsize::MIN)
                    .unwrap()
                    .is_pending()
            );
        }
        panic!("phase did not become visible");
    }

    #[test]
    fn all_root_and_mutator_domains_invalidate_every_collection_phase() {
        for phase in [
            Phase::FreeSlots,
            Phase::Fixed,
            Phase::Native,
            Phase::Host,
            Phase::Files,
            Phase::Control,
            Phase::Heap,
            Phase::Code,
        ] {
            for mutation in 0..8 {
                let mut vm = setup();
                vm.heap
                    .set_binding(&vm.global, "sentinel", Some(Value::Boolean(true)))
                    .unwrap();
                let zero = vm.num(Number::integer(0)).unwrap();
                let _zero_root = vm.roots.keep(zero.clone()).unwrap();
                vm.begin_vm_collection(None).unwrap();
                until(&mut vm, phase);
                let instructions = vm.stats.instructions;
                let mut held = None;
                match mutation {
                    0 => {
                        held = Some(vm.roots.keep(vm.global.clone()).unwrap());
                    }
                    1 => {
                        let _ = &mut vm.control.last_code;
                    }
                    2 => {
                        vm.control
                            .condition_types
                            .try_set(
                                String::from("root-probe"),
                                vm.global.clone(),
                                "test condition",
                            )
                            .unwrap();
                    }
                    3 => vm.close_files().unwrap(),
                    4 => vm
                        .heap
                        .set_binding(&vm.global, "sentinel", Some(Value::Boolean(false)))
                        .unwrap(),
                    5 => vm.insert_code(vm.functions.len(), vec![Function::default()]),
                    6 => {
                        let port = vm.current_ports[0].clone();
                        crate::files::call(&mut vm, "%current-port-set!", vec![zero, port])
                            .unwrap();
                        assert!(vm.heap.collection_unchanged());
                    }
                    7 => {
                        assert_eq!(vm.interaction_read_line().unwrap(), None);
                    }
                    _ => unreachable!(),
                }
                assert_eq!(vm.stats.instructions, instructions);
                assert_eq!(
                    vm.advance_vm_collection(None).unwrap(),
                    CollectionProgress::Invalidated,
                    "{phase:?} mutation={mutation}"
                );
                assert!(
                    vm.collection
                        .as_ref()
                        .is_none_or(|p| p.phase == Phase::Retired)
                );
                assert!(!vm.control.trace_valid());
                assert_eq!(
                    vm.advance_vm_collection(None).unwrap_err().kind,
                    ErrorKind::State
                );
                vm.try_collect_garbage().unwrap();
                assert_eq!(drain(&mut vm).values, ["7"]);
                drop(held);
            }
        }
    }

    #[test]
    fn root_clone_drop_and_debug_reads_do_not_restart_a_valid_plan() {
        let mut vm = setup();
        let held = vm.roots.keep(vm.global.clone()).unwrap();
        vm.begin_vm_collection(None).unwrap();
        until(&mut vm, Phase::Heap);
        let frames = vm.control.frames.as_ptr();
        let debug_instructions = vm.debug_snapshot(None).instructions;
        let instructions = vm.stats.instructions;
        let duplicate = held.clone();
        drop(held);
        let snapshot = vm.debug_snapshot(None);
        assert_eq!(snapshot.instructions, debug_instructions);
        assert_eq!(vm.stats.instructions, instructions);
        assert_eq!(vm.control.frames.as_ptr(), frames);
        assert!(vm.collection.as_ref().unwrap().unchanged(&vm));
        assert_eq!(
            vm.advance_vm_collection(None).unwrap(),
            CollectionProgress::Pending
        );
        vm.discard_vm_collection();
        assert_eq!(drain(&mut vm).values, ["7"]);
        drop(duplicate);
    }

    #[test]
    fn cancelled_plans_never_resume_but_the_same_vm_and_explicit_gc_recover() {
        for phase in [
            Phase::Fixed,
            Phase::Host,
            Phase::Control,
            Phase::Heap,
            Phase::Code,
        ] {
            let mut vm = setup();
            vm.begin_vm_collection(None).unwrap();
            until(&mut vm, phase);
            let cancellation = Cancellation::default();
            cancellation.cancel();
            assert_eq!(
                vm.advance_vm_collection(Some(&cancellation))
                    .unwrap_err()
                    .kind,
                ErrorKind::Cancelled
            );
            assert!(
                vm.collection
                    .as_ref()
                    .is_none_or(|p| p.phase == Phase::Retired)
            );
            assert!(!vm.control.trace_valid());
            assert_eq!(
                vm.advance_vm_collection(None).unwrap_err().kind,
                ErrorKind::State
            );
            assert_eq!(
                vm.advance_vm_collection(None).unwrap_err().kind,
                ErrorKind::State
            );
            vm.try_collect_garbage().unwrap();
            assert_eq!(drain(&mut vm).values, ["7"]);
        }
        let mut vm = setup();
        vm.since_gc = vm.limits.gc_interval;
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(
            vm.collection
                .as_ref()
                .is_none_or(|p| p.phase == Phase::Retired)
        );
        assert!(!vm.control.trace_valid());
        assert_eq!(
            vm.advance_vm_collection(None).unwrap_err().kind,
            ErrorKind::State
        );
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    #[test]
    fn gc_maintenance_does_not_charge_scheme_instructions_or_repeat_debug_events() {
        fn run(interval: usize) -> (crate::Evaluation, Vec<(u64, usize, String)>) {
            let mut vm = Vm::new(Default::default()).unwrap();
            vm.enable_interaction().unwrap();
            vm.start("(let loop ((n 3)) (if (= n 0) 42 (loop (- n 1))))")
                .unwrap();
            vm.debugger.trace(DebugTrace::Instructions);
            vm.limits.gc_interval = interval;
            let result = drain(&mut vm);
            let history = vm
                .debugger
                .history()
                .iter()
                .map(|e| (e.instructions, e.pc, e.operation.clone()))
                .collect();
            (result, history)
        }
        let (baseline, events) = run(usize::MAX);
        let (frequent, repeated) = run(1);
        assert_eq!(baseline.values, frequent.values);
        assert_eq!(
            baseline.statistics.instructions,
            frequent.statistics.instructions
        );
        assert_eq!(events, repeated);
        assert!(frequent.statistics.collections > baseline.statistics.collections);
    }

    #[test]
    fn completion_collection_yields_and_flushes_each_host_stream_once() {
        let mut vm = Vm::new(Default::default()).unwrap();
        let io = Arc::new(EmptyIo(AtomicUsize::new(0)));
        vm.set_host_io(Some(io.clone())).unwrap();
        vm.start("(make-vector 8192 42)").unwrap();
        while !vm.finishing {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        let instructions = vm.stats.instructions;
        let collections = vm.heap.collections;
        let mut pauses = 0;
        let result = loop {
            match vm.run_slice(1).unwrap() {
                RunState::Yielded => pauses += 1,
                RunState::Complete(result) => break result,
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected host wait"),
            }
            assert_eq!(vm.stats.instructions, instructions);
            assert_eq!(io.0.load(Ordering::Relaxed), 2);
        };
        assert!(pauses > 128);
        assert_eq!(io.0.load(Ordering::Relaxed), 2);
        assert_eq!(result.statistics.instructions, instructions);
        assert_eq!(vm.heap.collections, collections + 1);
        let last = vm.vector_ref(&result.objects[0], 8191).unwrap();
        assert_eq!(vm.write_value(&last).unwrap(), "42");
    }

    #[test]
    fn explicit_collection_between_every_slice_allows_completion() {
        let mut vm = Vm::default();
        let io = Arc::new(EmptyIo(AtomicUsize::new(0)));
        vm.set_host_io(Some(io.clone())).unwrap();
        vm.start("(vector-length (make-vector 512 42))").unwrap();
        for _ in 0..4096 {
            vm.try_collect_garbage().unwrap();
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["512"]);
                assert_eq!(io.0.load(Ordering::Relaxed), 2);
                assert!(vm.collection.is_none());
                return;
            }
        }
        panic!("explicit GC continually restarted completion collection");
    }

    #[test]
    fn completed_finish_collection_observes_changes_before_returning() {
        for publish in [false, true] {
            let mut vm = setup();
            while !vm.finishing {
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.collection.as_ref().unwrap().phase, Phase::Done);
            let instructions = vm.stats.instructions;
            let mut held = None;
            if publish {
                held = Some(vm.roots.keep(vm.global.clone()).unwrap());
            } else {
                let _ = &mut vm.control.last_code;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert_eq!(vm.stats.instructions, instructions);
            assert_ne!(vm.collection.as_ref().unwrap().phase, Phase::Done);
            assert_eq!(drain(&mut vm).values, ["7"]);
            assert!(vm.collection.is_none());
            drop(held);
        }
    }

    #[test]
    fn exhausted_instruction_budget_does_not_start_automatic_gc() {
        let mut vm = setup();
        vm.limits.instructions = vm.stats.instructions;
        vm.since_gc = vm.limits.gc_interval;
        let collections = vm.heap.collections;
        assert_eq!(
            vm.run_inner(1, false, &mut None).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert!(vm.collection.is_none());
        assert_eq!(vm.heap.collections, collections);
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Resource);
        assert!(!vm.is_running());
        assert!(vm.collection.is_none());
    }

    #[test]
    fn error_return_does_not_finish_collection_of_the_live_heap() {
        let mut collected = [false; 2];
        for (index, cancelled) in [false, true].into_iter().enumerate() {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define retained (make-vector 8192 17))").unwrap();
            vm.start("(error 'fault \"expected\")").unwrap();
            vm.limits.gc_interval = usize::MAX;
            vm.gc_objects = usize::MAX;
            vm.gc_bytes = usize::MAX;
            vm.since_gc = 0;
            let collections = vm.heap.collections;
            if cancelled {
                vm.cancel();
            }
            let failure = loop {
                match vm.run_slice(1) {
                    Err(error) => break error,
                    Ok(RunState::Yielded) => {}
                    _ => panic!("expected failure"),
                }
            };
            assert_eq!(
                failure.kind,
                if cancelled {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Uncaught
                }
            );
            assert!(!vm.is_running());
            collected[index] = vm.heap.collections != collections;
        }
        assert_eq!(
            collected,
            [false, false],
            "error or cancellation return scanned all live roots"
        );
    }

    fn failed_vm() -> Vm {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained (make-vector 8192 17)) (define kept 42)")
            .unwrap();
        assert_eq!(
            vm.eval("(let ((local (vector 9))) (error 'fault \"expected\"))")
                .unwrap_err()
                .kind,
            ErrorKind::Uncaught
        );
        assert!(vm.has_deferred_collection());
        vm
    }
    fn maintain(vm: &mut Vm) -> usize {
        for count in 1..100_000 {
            if vm
                .collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .unwrap()
                .is_ready()
            {
                return count;
            }
        }
        panic!("maintenance did not complete");
    }
    #[test]
    fn deferred_maintenance_preserves_debug_roots_and_does_not_repeat_output() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define retained (make-vector 8192 17))").unwrap();
        let io = Arc::new(EmptyIo(AtomicUsize::new(0)));
        vm.set_host_io(Some(io.clone())).unwrap();
        vm.debugger.trace(DebugTrace::Instructions);
        assert_eq!(
            vm.eval("(let ((local (vector 9))) (error 'fault \"expected\"))")
                .unwrap_err()
                .kind,
            ErrorKind::Uncaught
        );
        let local = vm.inspect("local", 0).unwrap();
        assert!(local.contains('9'));
        assert_eq!(io.0.load(Ordering::Relaxed), 2);
        let instructions = vm.stats.instructions;
        let events = vm.debugger.history().len();
        let garbage = vm
            .heap
            .alloc(crate::heap::Object::Vector(
                vec![Value::Unspecified; 2048].into(),
                true,
            ))
            .unwrap();
        assert!(maintain(&mut vm) > 128);
        assert!(!vm.has_deferred_collection());
        assert_eq!(vm.stats.instructions, instructions);
        assert_eq!(vm.debugger.history().len(), events);
        assert_eq!(vm.inspect("local", 0).unwrap(), local);
        assert_eq!(io.0.load(Ordering::Relaxed), 2);
        assert!(vm.heap.get(&garbage).is_err());
        assert_eq!(
            vm.eval("(vector-ref retained 8191)").unwrap().values,
            ["17"]
        );
    }
    #[test]
    fn new_submission_finishes_deferred_collection_before_reading_source() {
        let mut vm = failed_vm();
        let mut submission = vm.prepare_named("recovery.ss", "(+ kept 1)").unwrap();
        let instructions = submission.vm.stats.instructions;
        let mut pauses = 0;
        while submission.vm.has_deferred_collection() {
            assert!(
                submission
                    .read_slice(core::num::NonZeroUsize::MIN)
                    .unwrap()
                    .is_pending()
            );
            assert!(submission.forms.is_empty());
            assert_eq!(submission.vm.stats.instructions, instructions);
            pauses += 1;
            assert!(pauses < 100_000);
        }
        assert!(pauses > 128);
        submission.start().unwrap();
        assert_eq!(drain(&mut vm).values, ["43"]);
    }
    #[test]
    fn cancelled_submission_maintenance_is_retryable_with_original_debug_state() {
        let mut vm = failed_vm();
        let local = vm.inspect("local", 0).unwrap();
        let mut submission = vm.prepare_named("interrupted.ss", "kept").unwrap();
        assert!(
            submission
                .read_slice(core::num::NonZeroUsize::MIN)
                .unwrap()
                .is_pending()
        );
        submission.vm.cancel();
        assert_eq!(
            submission
                .read_slice(core::num::NonZeroUsize::MIN)
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        drop(submission);
        assert!(vm.has_deferred_collection());
        assert_eq!(vm.inspect("local", 0).unwrap(), local);
        // 显式维护忽略已取消令牌，保持终止状态但可释放旧工作区。
        assert!(maintain(&mut vm) > 1);
        assert!(!vm.is_running());
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn deferred_collection_restarts_for_new_root_publication() {
        let mut vm = failed_vm();
        assert!(
            vm.collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .unwrap()
                .is_pending()
        );
        until(&mut vm, Phase::Heap);
        let late = vm
            .heap
            .alloc(crate::heap::Object::String(vec!['z'], true))
            .unwrap();
        let root = vm.roots.keep(late.clone()).unwrap();
        assert!(
            vm.collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .unwrap()
                .is_pending()
        );
        maintain(&mut vm);
        assert_eq!(vm.write_value(&root).unwrap(), "\"z\"");
        drop(root);
        maintain(&mut vm);
        assert!(vm.heap.get(&late).is_err());
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn retained_procedure_call_resumes_maintenance_before_dispatch() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        let proc = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
        vm.eval("(error 'fault \"expected\")").unwrap_err();
        assert!(vm.has_deferred_collection());
        let procedure = vm.roots.get(&proc).unwrap();
        vm.start_call(procedure, Vec::new()).unwrap();
        let instructions = vm.stats.instructions;
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        assert_eq!(vm.stats.instructions, instructions);
        assert_eq!(drain(&mut vm).values, ["42"]);
        assert!(!vm.has_deferred_collection());
    }
}

#[cfg(test)]
mod plan_retirement_tests {
    use super::*;
    use crate::{ErrorKind, RunState, heap::Value};
    use core::num::NonZeroUsize;
    use triomphe::Arc;
    fn fill(vm: &mut Vm, width: usize, symbol: &Arc<str>) {
        vm.begin_vm_collection(None).unwrap();
        for _ in 0..width {
            vm.collection
                .as_mut()
                .unwrap()
                .roots
                .push(Value::Symbol(symbol.clone().into()));
        }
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
        panic!("collection stalled");
    }
    #[test]
    fn discarded_plan_keeps_wide_roots_until_maintenance() {
        let mut vm = Vm::default();
        let symbol = Arc::<str>::from("old-plan-root");
        fill(&mut vm, 4096, &symbol);
        vm.discard_vm_collection();
        assert_eq!(
            Arc::strong_count(&symbol),
            4097,
            "discard synchronously released old plan roots"
        );
    }
    #[test]
    fn repeated_discard_and_begin_preserve_roots_and_cleanup_is_bounded_and_cancel_retryable() {
        for width in [65, 4096] {
            let mut vm = Vm::default();
            let symbol = Arc::<str>::from("repeated-discard");
            fill(&mut vm, width, &symbol);
            let instructions = vm.statistics().instructions;
            for _ in 0..3 {
                vm.discard_vm_collection();
                vm.begin_vm_collection(None).unwrap();
            }
            assert_eq!(Arc::strong_count(&symbol), width + 1);
            let token = Cancellation::default();
            token.cancel();
            assert_eq!(
                vm.poll_vm_collection(Some(&token)).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            assert_eq!(Arc::strong_count(&symbol), width + 1);
            let mut rounds = 0;
            while vm.collection.is_some() {
                let before = Arc::strong_count(&symbol);
                assert!(!vm.poll_vm_collection(None).unwrap());
                assert!((1..=64).contains(&(before - Arc::strong_count(&symbol))));
                rounds += 1;
                assert!(rounds < 100);
            }
            assert_eq!(rounds, width.div_ceil(64));
            assert_eq!(vm.statistics().instructions, instructions);
            drain(&mut vm);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn advance_errors_and_invalidation_retain_the_local_plan() {
        for cancelled in [false, true] {
            let mut vm = Vm::default();
            let symbol = Arc::<str>::from("local-plan-owner");
            fill(&mut vm, 4096, &symbol);
            if cancelled {
                let token = Cancellation::default();
                token.cancel();
                assert_eq!(
                    vm.advance_vm_collection(Some(&token)).unwrap_err().kind,
                    ErrorKind::Cancelled
                );
            } else {
                vm.invalidate_vm_collection();
                assert_eq!(
                    vm.advance_vm_collection(None).unwrap(),
                    CollectionProgress::Invalidated
                );
            }
            assert_eq!(Arc::strong_count(&symbol), 4097);
            assert_eq!(
                vm.advance_vm_collection(None).unwrap_err().kind,
                ErrorKind::State
            );
            drain(&mut vm);
            assert_eq!(Arc::strong_count(&symbol), 1);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn real_control_root_pages_survive_invalidated_scan_without_double_sweep() {
        let mut vm = Vm::default();
        let symbol = Arc::<str>::from("actual-control-root");
        vm.control.record_uids =
            alloc::vec![(symbol.clone().into(), Value::Symbol(symbol.clone().into())); 4096].into();
        vm.begin_vm_collection(None).unwrap();
        for _ in 0..100_000 {
            if Arc::strong_count(&symbol) >= 8705 {
                break;
            }
            assert_eq!(
                vm.advance_vm_collection(None).unwrap(),
                CollectionProgress::Pending
            );
        }
        let queued = Arc::strong_count(&symbol) - 8193;
        assert!(queued >= 512);
        vm.invalidate_vm_collection();
        assert!(!vm.poll_vm_collection(None).unwrap());
        assert_eq!(Arc::strong_count(&symbol), 8193 + queued);
        while vm
            .collection
            .as_ref()
            .is_some_and(|p| p.phase == Phase::Retired)
        {
            let before = Arc::strong_count(&symbol);
            vm.poll_vm_collection(None).unwrap();
            assert!(before - Arc::strong_count(&symbol) <= 64);
        }
        assert_eq!(Arc::strong_count(&symbol), 8193);
        vm.control.record_uids.clear();
        drain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
    #[test]
    fn retired_roots_are_not_dereferenced_even_when_handles_are_stale() {
        let mut vm = Vm::default();
        vm.begin_vm_collection(None).unwrap();
        for _ in 0..4096 {
            vm.collection
                .as_mut()
                .unwrap()
                .roots
                .push(Value::Object(usize::MAX));
        }
        vm.discard_vm_collection();
        drain(&mut vm);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
    #[test]
    fn automatic_slices_drain_retired_plan_without_executing_scheme() {
        let mut vm = Vm::default();
        vm.start("42").unwrap();
        let symbol = Arc::<str>::from("running-plan");
        fill(&mut vm, 4096, &symbol);
        vm.discard_vm_collection();
        let instructions = vm.statistics().instructions;
        for _ in 0..64 {
            let before = Arc::strong_count(&symbol);
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert_eq!(before - Arc::strong_count(&symbol), 64);
            assert_eq!(vm.statistics().instructions, instructions);
        }
        assert_eq!(Arc::strong_count(&symbol), 1);
        loop {
            if let RunState::Complete(result) = vm.run_slice(1000).unwrap() {
                assert_eq!(result.values, ["42"]);
                break;
            }
        }
    }
}

#[cfg(test)]
mod heap_roots_retirement_tests {
    use super::*;
    use crate::{RunState, heap::Value};
    use core::num::NonZeroUsize;
    use triomphe::Arc;
    fn fill_heap(vm: &mut Vm, symbol: &Arc<str>) -> usize {
        vm.control.record_uids =
            alloc::vec![(symbol.clone().into(), Value::Symbol(symbol.clone().into())); 4096].into();
        vm.begin_vm_collection(None).unwrap();
        for _ in 0..100_000 {
            if vm.collection.as_ref().unwrap().phase == Phase::Heap {
                let queued = Arc::strong_count(symbol) - 8193;
                assert!(queued >= 4096);
                assert!(vm.collection.as_ref().unwrap().roots.is_empty());
                return queued;
            }
            assert_eq!(
                vm.advance_vm_collection(None).unwrap(),
                CollectionProgress::Pending
            );
        }
        panic!("VM did not transfer roots to heap");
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
        panic!("collection stalled");
    }
    #[test]
    fn heap_roots_retirement_real_transfer_then_invalidation_keeps_every_root_and_retries() {
        let mut vm = Vm::default();
        let symbol = Arc::<str>::from("transferred-heap-root");
        let queued = fill_heap(&mut vm, &symbol);
        let instructions = vm.statistics().instructions;
        vm.invalidate_vm_collection();
        assert!(!vm.poll_vm_collection(None).unwrap());
        assert!(vm.collection.is_none() && vm.heap.has_retired_collection());
        for _ in 0..3 {
            vm.begin_vm_collection(None).unwrap();
        }
        assert_eq!(Arc::strong_count(&symbol), 8193 + queued);
        let token = Cancellation::default();
        token.cancel();
        assert_eq!(
            vm.poll_vm_collection(Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(Arc::strong_count(&symbol), 8193 + queued);
        for _ in 0..1000 {
            if !vm.heap.has_retired_collection() {
                break;
            }
            let before = Arc::strong_count(&symbol);
            assert!(!vm.poll_vm_collection(None).unwrap());
            assert!(before - Arc::strong_count(&symbol) <= 64);
            assert!(vm.collection.is_none());
        }
        assert!(!vm.heap.has_retired_collection());
        assert_eq!(Arc::strong_count(&symbol), 8193);
        assert_eq!(vm.statistics().instructions, instructions);
        vm.control.record_uids.clear();
        drain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
    #[test]
    fn heap_roots_retirement_rejected_supply_keeps_plan_owner_until_cleanup() {
        let mut vm = Vm::default();
        vm.begin_vm_collection(None).unwrap();
        let symbol = Arc::<str>::from("refused-plan-roots");
        let plan = vm.collection.as_mut().unwrap();
        plan.phase = Phase::Control;
        for _ in 0..4096 {
            plan.roots.push(Value::Symbol(symbol.clone().into()));
        }
        // Removing the receiver exercises refusal after control enumeration,
        // without invoking a VM invalidation shortcut before the supply call.
        vm.heap.discard_collection();
        let mut rejected = false;
        for _ in 0..1000 {
            match vm.advance_vm_collection(None) {
                Ok(CollectionProgress::Pending) => {}
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::State);
                    rejected = true;
                    break;
                }
                other => panic!("unexpected result {other:?}"),
            }
        }
        assert!(rejected);
        assert_eq!(Arc::strong_count(&symbol), 4097);
        assert_eq!(vm.collection.as_ref().unwrap().phase, Phase::Retired);
        drain(&mut vm);
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
    #[test]
    fn heap_roots_retirement_automatic_slices_do_not_execute_scheme() {
        let mut vm = Vm::default();
        vm.start("42").unwrap();
        let symbol = Arc::<str>::from("automatic-heap-roots");
        fill_heap(&mut vm, &symbol);
        vm.discard_vm_collection();
        vm.deferred_collection = true;
        let instructions = vm.statistics().instructions;
        for _ in 0..8 {
            let before = Arc::strong_count(&symbol);
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            assert!((1..=64).contains(&(before - Arc::strong_count(&symbol))));
            assert_eq!(vm.statistics().instructions, instructions);
        }
        vm.control.record_uids.clear();
        for _ in 0..100_000 {
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["42"]);
                assert_eq!(Arc::strong_count(&symbol), 1);
                return;
            }
        }
        panic!("execution stalled");
    }
}
