use super::Vm;
use crate::{ErrorKind, Limits, Result, RunState};

/// Pause actual language calls at their internal successor boundary.
pub struct InvocationSuccessorProbe {
    vm: Vm,
}
impl InvocationSuccessorProbe {
    pub fn new(kind: usize) -> Result<Self> {
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42) (define (target . xs) 42)")?;
        if kind == 5 {
            vm.eval("(define wrapped (condition-accessor (record-type-descriptor &message) condition-message)) (define condition-one (make-message-condition \"kept\"))")?;
        }
        if kind == 6 {
            vm.add_library_source_named(
                "successor-init.sls",
                "(library (successor-init) (export x) (import (rnrs)) (define x (list 42)))",
            )?;
        }
        let source = [
            "(apply target '(1 2))",
            "(call-with-values (lambda () (values 1 2)) target)",
            "(call/cc (lambda (k) (k 42)))",
            "(dynamic-wind (lambda () #f) (lambda () 42) (lambda () #f))",
            "(with-exception-handler (lambda (x) 42) (lambda () (raise-continuable 42)))",
            "(wrapped condition-one)",
            "(environment '(successor-init))",
        ][kind];
        vm.start(source)?;
        for _ in 0..100000 {
            if vm.control.pending_successor {
                vm.try_collect_garbage()?;
                return Ok(Self { vm });
            }
            assert!(matches!(vm.run_slice(1)?, RunState::Yielded));
        }
        panic!("no internal successor boundary")
    }
    pub fn dispatch(&mut self) -> Result<()> {
        assert!(self.vm.control.pending_successor);
        let instructions = self.vm.stats.instructions;
        let result = self.vm.step(&mut None);
        assert_eq!(self.vm.stats.instructions, instructions);
        result
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert!(!self.vm.control.pending_successor);
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        heap::{Object, Value},
        vm::Bundle,
    };
    use alloc::vec;
    use triomphe::Arc;

    fn empty_running() -> Vm {
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        vm.start("kept").unwrap();
        vm.clear_frames();
        vm.drain_execution_retirement(None).unwrap();
        vm
    }

    #[test]
    fn invoke_successor_seven_language_boundaries_recover() {
        for kind in 0..7 {
            let mut probe = InvocationSuccessorProbe::new(kind).unwrap();
            probe.dispatch().unwrap();
            probe.recover().unwrap();
        }
    }

    #[test]
    fn invoke_successor_long_apply_chain_is_sliced_without_extra_instructions() {
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })
        .unwrap();
        vm.eval("(define chain (let loop ((n 2000) (tail (list + '(1 2)))) (if (= n 0) tail (loop (- n 1) (list apply tail)))))").unwrap();
        vm.start("(apply apply chain)").unwrap();
        let mut boundaries = 0;
        for _ in 0..200000 {
            let internal = vm.control.pending_successor;
            let before = vm.stats.instructions;
            let state = vm.run_slice(1).unwrap();
            if internal {
                boundaries += 1;
                assert_eq!(vm.stats.instructions, before);
            }
            if let RunState::Complete(result) = state {
                assert_eq!(result.values, ["3"]);
                assert!(boundaries >= 2000);
                return;
            }
        }
        panic!("successor chain did not finish")
    }

    #[test]
    fn invoke_successor_pending_roots_survive_gc_at_exact_instruction_limit() {
        let mut vm = empty_running();
        let value = vm.heap.alloc(Object::String(vec!['g'], false)).unwrap();
        vm.defer_invocation(Value::Primitive("values"), vec![value.clone()])
            .unwrap();
        vm.limits.instructions = vm.stats.instructions;
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&value).is_ok());
        for _ in 0..100000 {
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["\"g\""]);
                assert_eq!(result.statistics.instructions, vm.limits.instructions);
                return;
            }
        }
        panic!("uncharged successor did not complete")
    }

    #[test]
    fn invoke_successor_cancel_retires_wide_pending_without_executing_target() {
        let mut vm = empty_running();
        let marker = Arc::<str>::from("successor-owned-input");
        vm.defer_invocation(
            Value::Boolean(false),
            vec![Value::Symbol(marker.clone().into()); 4096],
        )
        .unwrap();
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(Arc::strong_count(&marker), 4097);
        assert!(!vm.control.pending_successor);
        for _ in 0..100000 {
            let before = Arc::strong_count(&marker);
            let done = vm.advance_execution_retirement(None).unwrap();
            assert!(before - Arc::strong_count(&marker) <= 64);
            if done {
                break;
            }
        }
        assert_eq!(Arc::strong_count(&marker), 1);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }

    #[test]
    fn invoke_successor_nested_expansion_restores_pending_charge_marker() {
        let mut vm = empty_running();
        let value = vm.heap.alloc(Object::String(vec!['s'], false)).unwrap();
        vm.defer_invocation(Value::Primitive("values"), vec![value.clone()])
            .unwrap();
        let result: Bundle = vm
            .call_expansion(
                Value::Primitive("values"),
                vec![Value::Boolean(true)],
                10000,
            )
            .unwrap();
        assert_eq!(result, [Value::Boolean(true)]);
        assert!(vm.control.pending_successor);
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&value).is_ok());
        for _ in 0..100000 {
            if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                assert_eq!(result.values, ["\"s\""]);
                return;
            }
        }
        panic!("restored successor did not finish")
    }

    #[test]
    fn invoke_successor_tail_error_preserves_source_diagnostics() {
        let mut vm = Vm::default();
        let error = vm
            .eval_named(
                "successor-trace.ss",
                "(define (outer) (apply apply (list car '(1 2)))) (outer)",
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Arity);
        assert!(error.span.is_some());
        assert!(
            error
                .calls
                .as_ref()
                .unwrap()
                .frames
                .iter()
                .any(|frame| frame.procedure == "outer")
        );
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
}
