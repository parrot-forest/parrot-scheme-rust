//! A failed stack admission must not destroy its unbounded input on return.
use super::{Vm, execution_retirement::MAX_EXPANSION_DEPTH, retirement::RetiredContinuation};
use crate::{Cancellation, Error, ErrorKind, Result};

pub(super) type Slots = [Option<RetiredContinuation>; MAX_EXPANSION_DEPTH + 1];

impl Vm {
    pub(super) fn reject_admission(&mut self, payload: RetiredContinuation, error: Error) -> Error {
        // All three producers return Resource, Cancelled or State and immediately
        // propagate with `?`. run_inner does not route these errors to Scheme
        // handlers. Thus a failed admission terminates this dispatch: it cannot
        // reenter the Apply loop or reject another payload at the same depth.
        // Nested expansion has a separate depth slot. Both a new dispatch and a
        // new host admission drain this ownership before executing more code.
        debug_assert!(matches!(
            error.kind,
            ErrorKind::Resource | ErrorKind::Cancelled | ErrorKind::State
        ));
        let depth = self.control.activations.len();
        let slot = &mut self.control.retirement_mut().retired_admission[depth];
        assert!(
            slot.is_none(),
            "one failed stack admission per dispatch depth"
        );
        *slot = Some(payload);
        error
    }
    pub(super) fn has_admission_retirement(&self) -> bool {
        self.control
            .retirement()
            .is_some_and(|r| r.retired_admission.iter().any(Option::is_some))
    }
    pub(super) fn advance_admission_retirement(
        &mut self,
        token: Option<&Cancellation>,
    ) -> Result<()> {
        if let Some(token) = token {
            token.check()?;
        }
        let Some(index) = self
            .control
            .retirement()
            .and_then(|r| r.retired_admission.iter().position(Option::is_some))
        else {
            return Ok(());
        };
        let retired = self.control.retirement_mut().retired_admission[index]
            .as_mut()
            .unwrap();
        let before = retired.workspace_bytes();
        let limit = self.heap.retirement_workspace_limit(before);
        let result = retired.advance(64, limit);
        self.heap
            .update_retirement_workspace(before, retired.workspace_bytes());
        if result? {
            self.control.retirement_mut().retired_admission[index] = None;
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
enum Input {
    Frame(super::Frame),
    Dynamic(super::Dynamic),
    Bundle(super::Bundle),
}
#[cfg(any(test, feature = "test-support"))]
pub struct AdmissionRetirementProbe {
    vm: Vm,
    input: Option<Input>,
    marker: triomphe::Arc<str>,
}
#[cfg(any(test, feature = "test-support"))]
impl AdmissionRetirementProbe {
    pub fn new(kind: u8) -> Result<Self> {
        use super::{Continuation, Dynamic, DynamicKind, Frame};
        use crate::heap::Value;
        use alloc::{boxed::Box, vec, vec::Vec};
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.drain_execution_retirement(None)?;
        vm.control.frames = Vec::new();
        vm.control.dynamic = Vec::new();
        vm.operand_values = 0;
        let marker = triomphe::Arc::<str>::from("admission-refusal");
        let values = || vec![Value::Symbol(marker.clone().into()); 4096];
        let input = match kind {
            0 => {
                let mut target = Continuation {
                    frames: vec![Frame::Preserve(values())],
                    dynamic: Vec::new(),
                    activation: 0,
                };
                for _ in 0..32 {
                    target = Continuation {
                        frames: vec![Frame::Transfer {
                            target: Box::new(target),
                            values: Vec::new(),
                            entering: None,
                        }],
                        dynamic: Vec::new(),
                        activation: 0,
                    };
                }
                Input::Frame(Frame::Transfer {
                    target: Box::new(target),
                    values: Vec::new(),
                    entering: None,
                })
            }
            1 => Input::Dynamic(Dynamic {
                id: 1,
                kind: DynamicKind::Wind {
                    before: Value::Unspecified,
                    after: Value::Unspecified,
                    handlers: (0..4096)
                        .map(|id| Dynamic {
                            id,
                            kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                        })
                        .collect(),
                },
            }),
            2 => {
                vm.control.frames.push(Frame::Code {
                    function: 0,
                    ip: 0,
                    env: Value::Nil,
                    stack: Vec::new(),
                });
                Input::Bundle(values())
            }
            _ => {
                return Err(Error::try_message(
                    ErrorKind::Range,
                    "Unknown admission probe",
                ));
            }
        };
        Ok(Self {
            vm,
            input: Some(input),
            marker,
        })
    }
    pub fn admit(&mut self) -> Result<()> {
        match self.input.take().expect("one probe admission") {
            Input::Frame(frame) => self.vm.push_frame(frame),
            Input::Dynamic(context) => self.vm.push_dynamic(context),
            Input::Bundle(values) => self.vm.push_bundle(values),
        }
    }
    pub fn references(&self) -> usize {
        triomphe::Arc::strong_count(&self.marker)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.drain_execution_retirement(None)?;
        self.vm.attach_budget(None);
        self.vm.limits = crate::Limits::default();
        self.vm.cancellation = Cancellation::default();
        let value = self.vm.eval("(+ 20 22)")?;
        assert_eq!(value.values, ["42"]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Activation, Continuation, Dynamic, DynamicKind, Frame};
    use super::*;
    use crate::{ResourceLimits, RunState, heap::Value, resources::ResourceBudget};
    use alloc::{vec, vec::Vec};
    use triomphe::Arc;

    fn exhausted() -> ResourceBudget {
        let budget = ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        budget
    }
    fn drain(p: &mut AdmissionRetirementProbe) {
        let before_instructions = p.vm.stats.instructions;
        let mut rounds = 0;
        loop {
            let before = p.references();
            let complete = p.advance().unwrap();
            assert!(before - p.references() <= 64);
            assert_eq!(p.vm.stats.instructions, before_instructions);
            rounds += 1;
            if complete {
                break;
            }
            assert!(rounds < 10000);
        }
        assert!(rounds >= 64);
        assert_eq!(p.references(), 1);
    }
    #[test]
    fn admission_budget_rejection_preserves_payload_accounting_and_error_order() {
        for kind in [0, 1] {
            for frame_limit in [false, true] {
                let mut p = AdmissionRetirementProbe::new(kind).unwrap();
                let budget = exhausted();
                let usage = budget.usage();
                p.vm.attach_budget(Some(budget.clone()));
                if frame_limit && kind == 0 {
                    p.vm.limits.frames = 0;
                }
                let before = p.references();
                let error = p.admit().unwrap_err();
                assert_eq!(error.kind, ErrorKind::Resource);
                assert_eq!(
                    error.message,
                    if frame_limit && kind == 0 {
                        "Frame limit exceeded"
                    } else {
                        "Allocation budget exhausted"
                    }
                );
                assert_eq!(p.references(), before);
                assert!(p.vm.control.frames.is_empty());
                assert!(p.vm.control.dynamic.is_empty());
                assert_eq!(p.vm.operand_values, 0);
                assert_eq!(budget.usage(), usage);
                drain(&mut p);
                p.recover().unwrap();
            }
        }
    }
    #[test]
    fn admission_missing_code_frame_keeps_bundle_until_bounded_maintenance() {
        let mut p = AdmissionRetirementProbe::new(2).unwrap();
        p.vm.control.frames.clear();
        let before = p.references();
        let error = p.admit().unwrap_err();
        assert_eq!(error.kind, ErrorKind::State);
        assert_eq!(error.message, "Missing code frame");
        assert_eq!(p.references(), before);
        assert_eq!(p.vm.operand_values, 0);
        drain(&mut p);
        p.recover().unwrap();
    }
    #[test]
    fn admission_cancelled_dynamic_retains_input_and_cancelled_cleanup_does_no_work() {
        let mut p = AdmissionRetirementProbe::new(1).unwrap();
        let budget = exhausted();
        p.vm.attach_budget(Some(budget.clone()));
        let usage = budget.usage();
        p.vm.cancellation.cancel();
        let before = p.references();
        assert_eq!(p.admit().unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(p.references(), before);
        assert_eq!(budget.usage(), usage);
        let token = p.vm.cancellation.clone();
        assert_eq!(
            p.vm.advance_execution_retirement(Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(p.references(), before);
        drain(&mut p);
        p.recover().unwrap();
    }
    #[test]
    fn admission_rejected_payload_drains_before_next_dispatch_without_instruction_charge() {
        let mut p = AdmissionRetirementProbe::new(0).unwrap();
        p.vm.start("42").unwrap();
        p.vm.drain_execution_retirement(None).unwrap();
        p.vm.limits.frames = 0;
        p.admit().unwrap_err();
        p.vm.limits.frames = crate::Limits::default().frames;
        let instructions = p.vm.stats.instructions;
        let before = p.references();
        assert!(matches!(p.vm.run_slice(1).unwrap(), RunState::Yielded));
        assert_eq!(p.vm.stats.instructions, instructions);
        assert!(before - p.references() <= 64);
        loop {
            if let RunState::Complete(value) = p.vm.run_slice(64).unwrap() {
                assert_eq!(value.values, ["42"]);
                break;
            }
        }
        assert_eq!(p.references(), 1);
    }
    #[test]
    fn admission_nested_activation_failure_slots_are_independent() {
        let mut p = AdmissionRetirementProbe::new(0).unwrap();
        let marker = p.marker.clone();
        p.vm.limits.frames = 0;
        for depth in 0..=MAX_EXPANSION_DEPTH {
            if depth != 0 {
                p.vm.control.activations.push(Activation {
                    continuation: Continuation {
                        frames: Vec::new(),
                        dynamic: Vec::new(),
                        activation: depth as u64,
                    },
                    pending: None,
                    pending_successor: false,
                    result: None,
                    delivery_pending: false,
                    exit_status: None,
                    statistics: Default::default(),
                    cancelled: false,
                });
            }
            let frame = Frame::Preserve(vec![Value::Symbol(marker.clone().into()); 1024]);
            let before = Arc::strong_count(&marker);
            p.vm.push_frame(frame).unwrap_err();
            assert_eq!(Arc::strong_count(&marker), before);
        }
        assert_eq!(
            p.vm.control
                .retirement()
                .unwrap()
                .retired_admission
                .iter()
                .filter(|s| s.is_some())
                .count(),
            MAX_EXPANSION_DEPTH + 1
        );
        p.vm.control.activations.clear();
        let unchanged = p.references();
        let token = Cancellation::default();
        token.cancel();
        assert_eq!(
            p.vm.advance_execution_retirement(Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(p.references(), unchanged);
        p.vm.drain_execution_retirement(None).unwrap();
        // The probe's original input and the external marker are still owned.
        assert_eq!(p.references(), 4098);
        p.admit().unwrap_err();
        p.vm.drain_execution_retirement(None).unwrap();
        assert_eq!(p.references(), 2);
        p.recover().unwrap();
    }
    #[test]
    fn admission_rejected_values_do_not_keep_dead_heap_objects_alive() {
        let mut p = AdmissionRetirementProbe::new(2).unwrap();
        let object =
            p.vm.heap
                .alloc(crate::heap::Object::Vector(Vec::new().into(), false))
                .unwrap();
        p.input = Some(Input::Bundle(vec![object.clone(); 4096]));
        p.vm.control.frames.clear();
        p.admit().unwrap_err();
        assert!(p.vm.heap.get(&object).is_ok());
        p.vm.try_collect_garbage().unwrap();
        assert!(p.vm.heap.get(&object).is_err());
        assert!(!p.vm.has_admission_retirement());
        p.recover().unwrap();
    }

    #[test]
    fn admission_cleanup_workspace_limit_preserves_input_and_accounts_recovery() {
        use crate::heap::Object;
        let mut p = AdmissionRetirementProbe::new(0).unwrap();
        p.vm.limits.frames = 0;
        p.admit().unwrap_err();
        let before = p.references();
        let size = p.vm.limits.heap_bytes - p.vm.heap.bytes - core::mem::size_of::<Object>();
        let filler =
            p.vm.heap
                .alloc(Object::Bytevector(vec![0; size], true))
                .unwrap();
        let full = p.vm.heap.bytes;
        let error = p.advance().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(
            error.message,
            "Continuation retirement workspace limit exceeded"
        );
        assert_eq!(p.references(), before);
        assert_eq!(p.vm.heap.bytes, full);
        p.vm.heap
            .replace(&filler, Object::Bytevector(Vec::new(), true))
            .unwrap();
        let without_workspace = p.vm.heap.bytes;
        assert!(!p.advance().unwrap());
        assert!(p.vm.heap.bytes > without_workspace);
        p.vm.drain_execution_retirement(None).unwrap();
        assert_eq!(p.vm.heap.bytes, without_workspace);
        assert_eq!(p.references(), 1);
        p.recover().unwrap();
    }
    #[cfg(feature = "std")]
    #[test]
    fn admission_rejected_nested_frames_drop_on_small_stack() {
        use alloc::boxed::Box;
        let mut p = AdmissionRetirementProbe::new(0).unwrap();
        let mut target = Continuation {
            frames: Vec::new(),
            dynamic: Vec::new(),
            activation: 0,
        };
        for _ in 0..4096 {
            target = Continuation {
                frames: vec![Frame::Transfer {
                    target: Box::new(target),
                    values: Vec::new(),
                    entering: Some(Dynamic {
                        id: 0,
                        kind: DynamicKind::Wind {
                            before: Value::Unspecified,
                            after: Value::Unspecified,
                            handlers: Vec::new(),
                        },
                    }),
                }],
                dynamic: Vec::new(),
                activation: 0,
            };
        }
        p.input = Some(Input::Frame(Frame::Transfer {
            target: Box::new(target),
            values: Vec::new(),
            entering: None,
        }));
        p.vm.limits.frames = 0;
        p.admit().unwrap_err();
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || drop(p))
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn admission_dispatch_failure_keeps_primary_error_and_allows_same_vm_reuse() {
        let mut p = AdmissionRetirementProbe::new(2).unwrap();
        // Do not retain the constructor's input while testing actual dispatch.
        p.input = None;
        for _ in 0..3 {
            p.vm.start("42").unwrap();
            p.vm.drain_execution_retirement(None).unwrap();
            p.vm.control.frames = vec![Frame::WindExit(Dynamic {
                id: 10,
                kind: DynamicKind::Wind {
                    before: Value::Unspecified,
                    after: Value::Primitive("error"),
                    handlers: Vec::new(),
                },
            })];
            p.vm.operand_values = 0;
            p.vm.control.dynamic = vec![Dynamic {
                id: 11,
                kind: DynamicKind::Handler(Value::Primitive("error")),
            }];
            p.vm.control.result = Some(vec![Value::Symbol(p.marker.clone().into()); 4096]);
            p.vm.control.delivery_pending = true;
            p.vm.limits.frames = 0;
            let before = p.references();
            let mut failure = None;
            for _ in 0..10000 {
                match p.vm.run_slice(1) {
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                    Ok(RunState::Yielded) => {
                        // Dynamic maintenance precedes frame admission. The
                        // hook and payload must remain untouched while waiting.
                        assert!(p.vm.control.pending.is_none());
                        assert_eq!(p.references(), before);
                    }
                    _ => panic!("missing frame admission failure"),
                }
            }
            let error = failure.expect("frame admission did not finish");
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.message, "Frame limit exceeded");
            assert!(!p.vm.running);
            assert!(p.vm.has_admission_retirement());
            assert_eq!(p.references(), before);
            p.recover().unwrap();
            assert_eq!(p.references(), 1);
        }
    }
}
