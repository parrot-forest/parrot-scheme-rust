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
        let input = Some(vec![Value::Symbol(marker.clone().into()); width]);
        Ok(Self {
            vm,
            input,
            proc,
            marker,
        })
    }
    pub fn primitive(name: &'static str, width: usize) -> Result<Self> {
        let mut probe = Self::new(0, width)?;
        probe.proc = Value::Primitive(name);
        Ok(probe)
    }
    pub fn token_start(width: usize) -> Result<Self> {
        let mut probe = Self::primitive("%port-token-start", 0)?;
        let list = probe
            .vm
            .list(&vec![Value::Character('a'); width], Value::Nil, true)?;
        let size = probe.vm.num(crate::Number::integer(width as i64))?;
        probe.input = Some(vec![
            Value::Nil,
            list,
            size.clone(),
            Value::Boolean(false),
            Value::Boolean(false),
            Value::Boolean(false),
            size,
        ]);
        probe.vm.heap.prepare_vector_allocation_probe()?;
        Ok(probe)
    }
    pub fn custom_position(name: &'static str) -> Result<(Self, crate::Root)> {
        let mut probe = Self::primitive(name, 0)?;
        let vm = &mut probe.vm;
        let mut port = crate::ports::Port::new(vec![97; 129], true, true, true);
        port.position = 1;
        port.revision = 17;
        port.custom = Some(vec![Value::Primitive("values"); 5]);
        port.enable_duplex()?;
        let cookie = Value::symbol("opaque-cookie")?;
        port.save_bookmark(&mut vm.heap, &cookie)?;
        let port = vm.heap.alloc(Object::Port(port))?;
        let root = vm.roots.keep(port.clone())?;
        let revision = vm.num(crate::Number::integer(17))?;
        let input = match name {
            "%custom-position-result" => {
                vec![port, revision, vm.list(&[cookie], Value::Nil, true)?]
            }
            "%custom-seek-result" => {
                let saved = vm.heap.alloc(Object::PortPosition {
                    owner: port.clone(),
                    cookie,
                    ahead: vec![98; 71],
                    eof: true,
                })?;
                vec![port, revision, saved, Value::Unspecified]
            }
            "%custom-marked-result" => {
                let count = vm.num(crate::Number::integer(1))?;
                let chars = vm.heap.alloc(Object::String(vec!['b'], true))?;
                vec![
                    port,
                    revision,
                    chars,
                    vm.list(&[count], Value::Nil, true)?,
                    cookie,
                ]
            }
            _ => unreachable!("unknown custom position probe"),
        };
        probe.input = Some(input);
        vm.heap.prepare_vector_allocation_probe()?;
        Ok((probe, root))
    }
    pub fn check_position(
        &self,
        root: &crate::Root,
        operation: &str,
        committed: bool,
    ) -> Result<()> {
        let value = self.vm.roots.get(root)?;
        let port = crate::ports::port_ref(&self.vm, &value)?;
        assert_eq!(port.revision, 17 + u64::from(committed));
        if operation == "%custom-seek-result" && committed {
            assert_eq!(port.position, 0);
            assert_eq!(port.data.as_slice(), &[98; 71]);
            assert!(port.exhausted);
            assert!(port.first_text_mark().is_none());
        } else {
            assert_eq!(port.position, 1);
            assert_eq!(
                port.data.len(),
                129 + usize::from(committed && operation == "%custom-marked-result")
            );
            assert!(port.first_text_mark().is_some());
        }
        Ok(())
    }
    pub fn vector_publication(kind: u8, width: usize) -> Result<Self> {
        let mut probe = Self::primitive(
            match kind {
                0 => "vector",
                1 => "make-vector",
                2 => "list->vector",
                _ => panic!("unknown vector publication kind"),
            },
            width,
        )?;
        if kind == 1 {
            let length = probe.vm.num(crate::Number::integer(width as i64))?;
            probe.input = Some(vec![length, Value::Symbol(probe.marker.clone().into())]);
        } else if kind == 2 {
            let list = probe
                .vm
                .list(probe.input.as_ref().unwrap(), Value::Nil, true)?;
            probe.input = Some(vec![list]);
        }
        let chunk = if kind == 1 { 256 } else { 64 };
        if kind != 0 && width > chunk {
            probe.perform()?;
            probe.vm.drain_execution_retirement(None)?;
            let wanted = if kind == 1 {
                2 + (width - 1) / chunk * chunk
            } else {
                width + 1 + (width - 1) / chunk * chunk
            };
            for _ in 0..100000 {
                if probe.references() == wanted {
                    break;
                }
                assert!(
                    probe.references() < wanted,
                    "missed final publication slice"
                );
                assert!(probe.vm.native_work.is_some());
                probe.vm.step(&mut None)?;
            }
            assert_eq!(probe.references(), wanted);
        }
        probe.vm.heap.prepare_vector_allocation_probe()?;
        Ok(probe)
    }
    pub fn publish_vector(&mut self) -> Result<()> {
        if self.input.is_some() {
            self.perform()
        } else {
            self.vm.step(&mut None)
        }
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
    fn managed_vector_actual_producers_retain_outputs_and_drain_bounded_slices() {
        for kind in 0..3 {
            let mut probe = InvokeInputProbe::vector_publication(kind, 4096).unwrap();
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap();
            budget.allocate(1).unwrap();
            probe.vm.attach_budget(Some(budget.clone()));
            let usage = budget.usage();
            let instructions = probe.vm.stats.instructions;
            assert_eq!(
                probe.publish_vector().unwrap_err().kind,
                ErrorKind::Resource
            );
            let retained = match kind {
                0 => 4097,
                1 => 4098,
                _ => 8193,
            };
            assert_eq!(probe.references(), retained, "producer {kind}");
            assert_eq!(budget.usage().allocation_bytes, usage.allocation_bytes);
            let mut done = false;
            for _ in 0..1000 {
                let before = probe.references();
                done = probe.advance().unwrap();
                // Vector entries are paged; ContainerFill's single fill value
                // is fixed metadata released with the final empty work item.
                assert!(before - probe.references() <= 65);
                assert_eq!(probe.vm.stats.instructions, instructions);
                if done {
                    break;
                }
            }
            assert!(done);
            probe.recover().unwrap();
        }
    }

    #[test]
    fn managed_vector_success_keeps_result_and_last_child_alive_through_gc() {
        for kind in 0..3 {
            let mut probe = InvokeInputProbe::vector_publication(kind, 4096).unwrap();
            probe.publish_vector().unwrap();
            probe.vm.drain_execution_retirement(None).unwrap();
            probe.vm.try_collect_garbage().unwrap();
            let value = probe.vm.control.result.as_ref().unwrap()[0].clone();
            let Object::Vector(values, mutable) = probe.vm.heap.get(&value).unwrap() else {
                panic!()
            };
            assert!(*mutable);
            assert_eq!(values.len(), 4096);
            assert_eq!(values[4095], Value::Symbol(probe.marker.clone().into()));
            probe.recover().unwrap();
        }
    }

    #[test]
    fn managed_vector_invocation_rejection_retains_arguments_until_maintenance() {
        let mut probe = InvokeInputProbe::primitive("vector", 4096).unwrap();
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        probe.vm.attach_budget(Some(budget.clone()));
        let before = probe.references();
        let usage = budget.usage();
        assert_eq!(probe.perform().unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(
            probe.references(),
            before,
            "heap rejection dropped arguments"
        );
        assert_eq!(budget.usage().allocation_bytes, usage.allocation_bytes);
        for _ in 0..1000 {
            let before = probe.references();
            let done = probe.advance().unwrap();
            assert!(before - probe.references() <= 64);
            if done {
                break;
            }
        }
        assert_eq!(probe.references(), 1);
        probe.recover().unwrap();
    }
    fn primitive_rejection_keeps_inputs(name: &'static str, kind: ErrorKind) {
        let mut probe = InvokeInputProbe::new(0, 4096).unwrap();
        probe.proc = Value::Primitive(name);
        let before = probe.references();
        assert_eq!(probe.perform().unwrap_err().kind, kind);
        assert!(
            probe.references() >= before,
            "primitive consumed input before maintenance"
        );
        loop {
            let before = probe.references();
            let done = probe.advance().unwrap();
            assert!(before - probe.references() <= 64);
            if done {
                break;
            }
        }
        probe.recover().unwrap();
    }
    #[test]
    fn invoke_primitive_arity_rejection_keeps_wide_inputs() {
        primitive_rejection_keeps_inputs("car", ErrorKind::Arity);
    }
    #[test]
    fn invoke_primitive_type_rejection_keeps_wide_inputs() {
        primitive_rejection_keeps_inputs("+", ErrorKind::Type);
    }
    #[test]
    fn invoke_primitive_all_dispatch_tables_keep_wide_inputs() {
        let tables: &[&[&'static str]] = &[
            crate::primitives::NAMES,
            crate::syntax::NAMES,
            crate::syntax::INTERNAL,
            crate::codecs::NAMES,
            crate::custom_ports::INTERNAL,
            crate::ports::NAMES,
            crate::ports::INTERNAL,
            crate::hashtables::NAMES,
            crate::hashtables::INTERNAL,
            crate::unicode::NAMES,
            crate::files::NAMES,
            crate::files::INTERNAL,
            crate::programs::NAMES,
            crate::evaluation::NAMES,
            crate::complex::NAMES,
            crate::flonums::NAMES,
            crate::promises::INTERNAL,
            crate::numeric::NAMES,
            crate::integers::NAMES,
            crate::enumerations::NAMES,
            crate::enumerations::INTERNAL,
            crate::bytevectors::NAMES,
            crate::records::NAMES,
            crate::records::INTERNAL,
        ];
        let mut names: alloc::collections::BTreeSet<_> =
            tables.iter().flat_map(|t| t.iter().copied()).collect();
        #[cfg(feature = "std")]
        names.extend(["%owned-read", "%owned-write"]);
        names.extend(crate::conditions::names());
        names.extend(["simple-conditions", "%standard-failure", "%file-options"]);
        let mut failures = Vec::new();
        for name in &names {
            let mut probe = InvokeInputProbe::new(0, 4096).unwrap();
            probe.proc = Value::Primitive(name);
            let before = probe.references();
            let _outcome = probe.perform();
            if probe.references() < before {
                failures.push((*name, before - probe.references()));
            }
        }
        assert!(
            failures.is_empty(),
            "{} dispatch names; premature input releases: {:?}",
            names.len(),
            failures
        );
    }
    #[test]
    fn invoke_primitive_first_slice_failure_retires_work_and_recovers() {
        for name in [
            "append",
            "string-append",
            "string=?",
            "string-ci=?",
            "boolean=?",
        ] {
            primitive_rejection_keeps_inputs(name, ErrorKind::Type);
        }
    }

    #[test]
    fn invoke_primitive_success_retires_unconsumed_comparison_inputs() {
        let mut probe = InvokeInputProbe::primitive("symbol=?", 4096).unwrap();
        probe.input.as_mut().unwrap()[0] = Value::symbol("different").unwrap();
        let expected = probe.references();
        probe.perform().unwrap();
        probe.vm.drain_execution_retirement(None).unwrap();
        for _ in 0..1000 {
            if probe.vm.native_work.is_none() {
                break;
            }
            probe.vm.step(&mut None).unwrap();
            assert_eq!(probe.references(), expected);
        }
        assert!(probe.vm.native_work.is_none());
        assert!(probe.vm.has_native_retirement());
        assert_eq!(
            probe.vm.control.result.as_deref(),
            Some(&[Value::Boolean(false)][..])
        );
        let instructions = probe.vm.stats.instructions;
        loop {
            let before = probe.references();
            let done = probe.advance().unwrap();
            assert!(before - probe.references() <= 64);
            assert_eq!(probe.vm.stats.instructions, instructions);
            if done {
                break;
            }
        }
        assert_eq!(probe.references(), 1);
        probe.recover().unwrap();
    }

    #[test]
    fn invoke_primitive_work_successor_drains_old_slot_before_receiver_failure() {
        let mut probe = InvokeInputProbe::primitive("apply", 4098).unwrap();
        let inputs = probe.input.as_mut().unwrap();
        inputs[0] = Value::Primitive("append");
        inputs[4097] = Value::Nil;
        let expected = probe.references();
        probe.perform().unwrap();
        for _ in 0..100000 {
            if probe.vm.control.pending_successor {
                break;
            }
            assert!(matches!(probe.vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        assert!(probe.vm.control.pending_successor);
        assert!(probe.vm.has_native_retirement());
        assert_eq!(probe.references(), expected);
        probe.vm.try_collect_garbage().unwrap();
        let instructions = probe.vm.stats.instructions;
        for _ in 0..100000 {
            match probe.vm.run_slice(1) {
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::Type);
                    assert!(probe.references() >= expected);
                    assert_eq!(probe.vm.stats.instructions, instructions);
                    loop {
                        let before = probe.references();
                        let done = probe.advance().unwrap();
                        assert!(before - probe.references() <= 64);
                        if done {
                            break;
                        }
                    }
                    assert!(!probe.vm.is_running());
                    probe.vm.try_collect_garbage().unwrap();
                    assert_eq!(probe.vm.eval("kept").unwrap().values, ["42"]);
                    assert_eq!(probe.references(), 1);
                    return;
                }
                Ok(RunState::Yielded) => (),
                _ => panic!("invalid append must fail"),
            }
        }
        panic!("receiver did not run");
    }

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
