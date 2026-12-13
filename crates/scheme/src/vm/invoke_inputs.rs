//! Controlled admission probes share the actual invocation and retirement paths.
use super::{Bundle, Continuation, Vm};
use crate::{
    Error, ErrorKind, Limits, Result,
    heap::{Object, Value},
};
use alloc::{collections::BTreeMap, vec, vec::Vec};
use triomphe::Arc;

pub struct InvokeInputProbe {
    vm: Vm,
    input: Option<Bundle>,
    proc: Value,
    marker: Arc<str>,
}
impl InvokeInputProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        if matches!(kind, 1..=3 | 9 | 12) {
            vm.eval(match kind {
                1 => "(define (target one) one)",
                9 => "(define target (case-lambda (() 1) ((x) x)))",
                _ => "(define (target . args) #t)",
            })?;
        }
        if matches!(kind, 4 | 8) {
            vm.register("callback", move |_| {
                if kind == 4 {
                    Err(Error::try_message(
                        ErrorKind::Host,
                        "legacy callback failure",
                    ))
                } else {
                    Ok(crate::Datum::Boolean(true))
                }
            })?;
        }
        if matches!(kind, 5 | 6 | 10) {
            let f = crate::NativeFunction::new(
                0,
                if kind == 5 { 0 } else { 4096 },
                move |context, _| {
                    if kind == 6 {
                        Err(Error::try_message(
                            ErrorKind::Host,
                            "private callback failure",
                        ))
                    } else {
                        let mut result = Vec::new();
                        result.try_reserve_exact(1).map_err(|_| {
                            Error::allocation_failed("Probe callback result allocation failed")
                        })?;
                        result.push(context.import(&crate::Datum::Boolean(true))?);
                        Ok(result)
                    }
                },
            )?;
            vm.add_native_library(crate::NativeLibrary::new(
                "invocation-probe",
                vec![1],
                BTreeMap::from([("callback".into(), f)]),
            )?)?;
        }
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let proc = match kind {
            0 => Value::Boolean(false),
            1..=3 | 9 | 12 => vm.lookup(&vm.global, "target")?,
            4 | 8 => Value::Host(0),
            5 | 6 | 10 => Value::NativeHost(0),
            7 => vm
                .heap
                .alloc(Object::Native(crate::records::Native::Predicate(
                    Value::Nil,
                )))?,
            11 => vm.heap.alloc(Object::Continuation(
                Arc::try_new(Continuation {
                    frames: Vec::new(),
                    dynamic: Vec::new(),
                    activation: 0,
                })
                .map_err(|_| Error::allocation_failed("Probe continuation allocation failed"))?,
            ))?,
            13 => Value::NativeHost(usize::MAX),
            _ => {
                return Err(Error::try_message(
                    ErrorKind::Range,
                    "Unknown invocation probe",
                ));
            }
        };
        if matches!(kind, 3 | 11) {
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })?;
            budget.allocate(1)?;
            vm.attach_budget(Some(budget));
        }
        if kind == 12 {
            vm.limits.frames = 0;
        }
        let marker = Arc::<str>::from("owned-call-arguments");
        let input = Some(vec![Value::Symbol(marker.clone()); width]);
        Ok(Self {
            vm,
            input,
            proc,
            marker,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        self.vm.invoke(
            self.proc.clone(),
            self.input.take().expect("one invocation"),
        )
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.attach_budget(None);
        self.vm.limits = Limits::default();
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        assert_eq!(self.references(), 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunState;
    #[test]
    fn invoke_inputs_dispatch_owners_survive_validation_success_and_callback_failures() {
        for kind in 0..14 {
            let mut p = InvokeInputProbe::new(kind, 4096).unwrap();
            let before = p.references();
            let outcome = p.perform();
            let expected = match kind {
                0 => Some(ErrorKind::Type),
                1 | 5 | 7 | 9 => Some(ErrorKind::Arity),
                3 | 11 | 12 => Some(ErrorKind::Resource),
                4 | 6 => Some(ErrorKind::Host),
                13 => Some(ErrorKind::State),
                _ => None,
            };
            assert_eq!(outcome.err().map(|e| e.kind), expected, "kind {kind}");
            assert!(p.references() >= before, "kind {kind} dropped call input");
            let instructions = p.vm.stats.instructions;
            for n in 0..100000 {
                let before = p.references();
                let done = p.advance().unwrap();
                assert!(before - p.references() <= 64);
                assert_eq!(p.vm.stats.instructions, instructions);
                if done {
                    break;
                }
                assert!(n < 99999);
            }
            p.recover().unwrap();
        }
    }
    #[test]
    fn invoke_inputs_successful_closure_keeps_bound_objects_after_argument_retirement() {
        let mut p = InvokeInputProbe::new(2, 4096).unwrap();
        let value = p.vm.heap.alloc(Object::String(vec!['g'], false)).unwrap();
        p.input.as_mut().unwrap()[4095] = value.clone();
        p.perform().unwrap();
        p.vm.try_collect_garbage().unwrap();
        assert!(p.vm.heap.get(&value).is_ok());
        loop {
            if let RunState::Complete(result) = p.vm.run_slice(1000).unwrap() {
                assert_eq!(result.values, ["#t"]);
                break;
            }
        }
        p.vm.try_collect_garbage().unwrap();
        assert!(p.vm.heap.get(&value).is_err());
        assert_eq!(p.vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn invoke_inputs_pending_cancel_keeps_all_arguments_before_cleanup() {
        let mut p = InvokeInputProbe::new(0, 4096).unwrap();
        p.vm.control.pending = Some((p.proc.clone(), p.input.take().unwrap()));
        let before = p.references();
        p.vm.cancel();
        assert_eq!(p.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(p.references(), before);
        p.vm.try_collect_garbage().unwrap();
        assert_eq!(p.references(), 1);
        assert_eq!(p.vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn invoke_inputs_catchable_arity_error_retires_before_scheme_handler() {
        let mut vm = Vm::default();
        vm.eval("(define seen 0) (define xs (vector->list (make-vector 4096 7)))")
            .unwrap();
        vm.start("(guard (e (else (set! seen (+ seen 1)) 42)) (apply (lambda (x) x) xs))")
            .unwrap();
        let mut saw = false;
        loop {
            match vm.run_slice(1).unwrap() {
                RunState::Complete(result) => {
                    assert_eq!(result.values, ["42"]);
                    break;
                }
                RunState::Yielded => saw |= vm.has_reset_retirement(),
                #[cfg(feature = "std")]
                _ => panic!("unexpected host wait"),
            }
        }
        assert!(saw);
        assert_eq!(vm.eval("seen").unwrap().values, ["1"]);
    }
}
