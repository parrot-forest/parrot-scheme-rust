//! Probes call the production condition paths under controlled resource failure.
use super::{Bundle, Vm};
use crate::{
    ErrorKind, Limits, Result,
    heap::{Object, Value},
};
use alloc::{vec, vec::Vec};
use triomphe::Arc;

pub struct ConditionTemporaryProbe {
    vm: Vm,
    arguments: Option<Bundle>,
    kind: u8,
    marker: Arc<str>,
}
impl ConditionTemporaryProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 10 && width > 2);
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        if kind == 8 {
            vm.eval("(define input (open-string-input-port \"(\"))")?;
        }
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let marker: Arc<str> = Arc::from("condition-marker");
        // Traced symbols let this ownership probe count releases without
        // changing Value or the production allocator. Language tests below use
        // genuine simple conditions and check component identity and order.
        let payload = vec![Value::Symbol(marker.clone().into()); width];
        let arguments = if kind == 8 {
            vec![vm.lookup(&vm.global, "input")?]
        } else if kind == 9 {
            Vec::new()
        } else if matches!(kind, 4 | 5) {
            payload
        } else if kind == 7 {
            vec![Value::Symbol(marker.clone().into())]
        } else {
            let input = vm.heap.alloc(Object::Condition(payload))?;
            if kind == 0 {
                vec![input, Value::Boolean(false)]
            } else if kind == 1 {
                vec![input; 65536 / width + 1]
            } else {
                vec![input]
            }
        };
        if kind == 2 {
            vm.limits.stack_values = width - 1;
        }
        if matches!(kind, 3 | 5) {
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })?;
            budget.allocate(1)?;
            vm.attach_budget(Some(budget));
        }
        if matches!(kind, 6 | 7) {
            vm.heap.prepare_vector_allocation_probe()?;
        }
        Ok(Self {
            vm,
            arguments: Some(arguments),
            kind,
            marker,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        let arguments = self.arguments.take().unwrap();
        if self.kind == 8 {
            crate::ports::lexical_failure(&mut self.vm, arguments[0].clone(), "Invalid datum")
                .map(|_| ())
        } else if self.kind == 9 {
            self.vm
                .failure_condition(
                    "&assertion",
                    "Invalid call",
                    Some(Value::Symbol(self.marker.clone().into())),
                    &[],
                )
                .map(|_| ())
        } else if matches!(self.kind, 4 | 5) {
            self.vm
                .condition(
                    if self.kind == 4 {
                        "unknown"
                    } else {
                        "&message"
                    },
                    arguments,
                )
                .map(|_| ())
        } else {
            self.vm.invoke(
                Value::Primitive(if self.kind == 7 {
                    "make-message-condition"
                } else {
                    "condition"
                }),
                arguments,
            )
        }
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn diagnostic_failed(failure: &crate::Error) -> bool {
        failure.diagnostic_allocation_failed
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.attach_budget(None);
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn condition_temporaries_failures_preserve_wide_components_and_fields() {
        let mut premature = Vec::new();
        for kind in 0..6 {
            let mut p = ConditionTemporaryProbe::new(kind, 4096).unwrap();
            let before = p.references();
            let usage = p.heap_usage();
            let failure = p.perform().unwrap_err();
            assert_eq!(
                failure.kind,
                match kind {
                    0 => ErrorKind::Assertion,
                    1 => ErrorKind::Restriction,
                    4 => ErrorKind::State,
                    _ => ErrorKind::Resource,
                }
            );
            assert_eq!(p.heap_usage(), usage);
            let expected = if matches!(kind, 4 | 5) {
                before
            } else {
                before + if kind == 1 { 65536 } else { 4096 }
            };
            if p.references() != expected {
                premature.push((kind, p.references(), expected));
            }
            let instructions = p.vm.stats.instructions;
            let mut done = false;
            for _ in 0..2048 {
                let before = p.references();
                done = p.advance().unwrap();
                assert!(before.saturating_sub(p.references()) <= 64);
                assert_eq!(instructions, p.vm.stats.instructions);
                if done {
                    break;
                }
            }
            assert!(done);
            p.recover().unwrap();
        }
        assert!(
            premature.is_empty(),
            "premature condition release: {premature:?}"
        );
    }

    #[test]
    fn condition_temporaries_nested_guards_gc_preserve_identity_and_instruction_costs() {
        let mut expected_cost = None;
        for slice in [1, 64] {
            let mut vm = Vm::default();
            vm.eval("(define a (make-message-condition \"first\")) (define b (make-message-condition \"second\")) (define (copies n v) (if (= n 0) '() (cons v (copies (- n 1) v)))) (define big (apply condition (copies 257 a)))").unwrap();
            vm.start(
                r#"
              (let ((c (condition big (condition b a))))
                (guard (outer
                         (else
                           (guard (inner
                                    (else
                                      (list (condition-message c)
                                            (eq? a (car (simple-conditions c)))
                                            (eq? b (list-ref (simple-conditions c) 257))
                                            (length (simple-conditions c))
                                            (condition? (condition))
                                            (lexical-violation? inner)
                                            (i/o-read-error? inner)
                                            (condition-message outer))))
                             (get-datum (open-string-input-port "(")))))
                  (assertion-violation 'test "invalid" c)))
            "#,
            )
            .unwrap();
            let mut steps = 0;
            let result = loop {
                steps += 1;
                assert!(steps < 100000);
                if steps % 97 == 0 {
                    vm.try_collect_garbage().unwrap();
                }
                match vm.run_slice(slice).unwrap() {
                    crate::RunState::Complete(result) => break result,
                    crate::RunState::Yielded => (),
                    #[cfg(feature = "std")]
                    _ => panic!("unexpected asynchronous wait"),
                }
            };
            assert_eq!(
                result.values,
                ["(\"first\" #t #t 259 #t #t #t \"invalid\")"]
            );
            if let Some(cost) = expected_cost {
                assert_eq!(result.statistics.instructions, cost);
            } else {
                expected_cost = Some(result.statistics.instructions);
            }
            assert_eq!(
                vm.eval("(condition-message a)").unwrap().values,
                ["\"first\""]
            );
        }
    }
    #[test]
    fn condition_temporaries_primary_errors_precede_exhausted_publication_budget() {
        let mut vm = Vm::default();
        vm.start("42").unwrap();
        vm.clear_frames();
        vm.drain_execution_retirement(None).unwrap();
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        vm.attach_budget(Some(budget));
        for (name, mut args, expected) in [
            ("make-message-condition", vec![], ErrorKind::Arity),
            ("condition?", vec![], ErrorKind::Arity),
            (
                "condition-message",
                vec![Value::Boolean(false)],
                ErrorKind::Assertion,
            ),
            (
                "condition",
                vec![Value::Boolean(false)],
                ErrorKind::Assertion,
            ),
        ] {
            let failure = match crate::primitives::call_retained(&mut vm, name, &mut args) {
                Err(failure) => failure,
                Ok(_) => panic!("invalid condition call accepted"),
            };
            assert_eq!(failure.kind, expected);
            assert!(!ConditionTemporaryProbe::diagnostic_failed(&failure));
        }
    }
}
