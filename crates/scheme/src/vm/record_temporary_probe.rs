//! The actual record entry points share these controlled failure boundaries.
use super::{Bundle, Vm};
use crate::{
    ErrorKind, Limits, Result,
    heap::{Object, Value},
    records::RecordType,
};
use alloc::vec;
use triomphe::Arc;

pub struct RecordTemporaryProbe {
    vm: Vm,
    arguments: Option<Bundle>,
    name: &'static str,
    marker: Arc<str>,
}
impl RecordTemporaryProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 12 && kind != 8 && width > 1);
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let marker: Arc<str> = Arc::from("record-marker");
        let uid: Arc<str> = Arc::from("record-probe");
        let type_spec = |length, nongenerative| RecordType {
            name: crate::heap::SymbolName::from(Arc::<str>::from("probe")),
            parent: None,
            uid: if nongenerative {
                Some(uid.clone().into())
            } else {
                None
            },
            sealed: false,
            opaque: false,
            declared_opaque: false,
            depth: 1,
            fields: vec![(marker.clone().into(), false); length],
            field_name_bytes: marker.len() * length,
            offset: 0,
        };
        let rtd = if matches!(kind, 2 | 3 | 5 | 6 | 7 | 10 | 11) {
            Some(crate::records::make_type(
                &mut vm,
                type_spec(if kind == 5 { 0 } else { width }, matches!(kind, 2 | 3)),
            )?)
        } else {
            None
        };
        let (name, arguments) = if matches!(kind, 5 | 6 | 10) {
            let fields = vm.list(
                &vec![Value::Symbol(marker.clone().into()); width],
                Value::Nil,
                true,
            )?;
            ("%make-record", vec![rtd.unwrap(), fields])
        } else if matches!(kind, 7 | 11) {
            ("record-type-field-names", vec![rtd.unwrap()])
        } else {
            let field = vm.list(
                &[
                    Value::symbol("immutable")?,
                    Value::Symbol(marker.clone().into()),
                ],
                Value::Nil,
                true,
            )?;
            let mut fields = vec![field; width];
            if kind == 0 {
                fields[width - 1] = vm.list(
                    &[
                        Value::symbol("invalid")?,
                        Value::Symbol(marker.clone().into()),
                    ],
                    Value::Nil,
                    true,
                )?;
            } else if kind == 1 {
                fields = vec![vm.list(
                    &vec![Value::Symbol(marker.clone().into()); width],
                    Value::Nil,
                    true,
                )?];
            }
            let fields = vm.heap.alloc(Object::Vector(fields.into(), true))?;
            (
                "make-record-type-descriptor",
                vec![
                    Value::symbol("probe")?,
                    Value::Boolean(false),
                    if matches!(kind, 2 | 3 | 9) {
                        Value::Symbol(uid.into())
                    } else {
                        Value::Boolean(false)
                    },
                    Value::Boolean(kind == 3),
                    Value::Boolean(false),
                    fields,
                ],
            )
        };
        if matches!(kind, 4 | 6 | 7) {
            // List traversal charges 48 bytes per visited pair. Let the full
            // temporary buffer form before denying the publication itself.
            let prelude = match kind {
                4 => 2 * width * 48,
                6 => width * 48,
                _ => 0,
            };
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: prelude as u64 + 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })?;
            budget.allocate(1)?;
            vm.attach_budget(Some(budget));
        }
        if kind >= 9 {
            vm.heap.prepare_vector_allocation_probe()?;
        }
        Ok(Self {
            vm,
            arguments: Some(arguments),
            name,
            marker,
        })
    }
    pub fn seed_uids(&mut self, count: usize) -> Result<()> {
        for i in 0..count {
            let prefix = if count == 64 && i < 32 {
                "prior"
            } else {
                "seed"
            };
            let key: Arc<str> = Arc::from(alloc::format!("{prefix}-{i:04}"));
            crate::records::make_type(
                &mut self.vm,
                RecordType {
                    name: key.clone().into(),
                    uid: Some(key.into()),
                    parent: None,
                    sealed: false,
                    opaque: false,
                    declared_opaque: false,
                    depth: 1,
                    fields: vec![],
                    field_name_bytes: 0,
                    offset: 0,
                },
            )?;
        }
        Ok(())
    }
    pub fn check_uids(&self, count: usize) {
        let table = &self.vm.control.record_uids;
        assert_eq!(table.len(), count);
        for (i, (key, value)) in table.iter().enumerate() {
            let prefix = if count == 64 && i < 32 {
                "prior"
            } else {
                "seed"
            };
            assert_eq!(key.as_ref(), alloc::format!("{prefix}-{i:04}"));
            assert_eq!(
                crate::records::descriptor(&self.vm, value)
                    .unwrap()
                    .uid
                    .as_ref(),
                Some(key)
            );
        }
    }
    pub fn retry_uid(&mut self, count: usize) -> Result<()> {
        self.check_uids(count);
        assert_eq!(self.vm.eval("(let ((make (lambda () (make-record-type-descriptor 'p #f 'record-probe #f #f '#())))) (eq? (make) (make)))")?.values,["#t"]);
        assert_eq!(self.vm.control.record_uids.len(), count + 1);
        Ok(())
    }
    pub fn perform(&mut self) -> Result<()> {
        self.vm
            .invoke(Value::Primitive(self.name), self.arguments.take().unwrap())?;
        while self.vm.native_work.is_some() {
            self.vm.step(&mut None)?;
        }
        Ok(())
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn assert_unpublished(&self, previous: (usize, usize)) {
        assert_eq!(self.heap_usage(), previous);
        assert!(
            !self
                .vm
                .control
                .record_uids
                .iter()
                .any(|(uid, _)| uid.as_ref() == "record-probe")
        );
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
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
    use alloc::vec::Vec;
    #[test]
    fn record_uid_pending_lookup_gc_cancel_and_retry() {
        use crate::{
            native_work::PendingWork,
            records::{RecordWork, TypePhase},
        };
        for steps in [1, 4, 8] {
            let mut p = RecordTemporaryProbe::new(9, 2).unwrap();
            let key: Arc<str> = Arc::from("界".repeat(16384));
            let original = crate::records::make_type(
                &mut p.vm,
                RecordType {
                    name: key.clone().into(),
                    uid: Some(key.clone().into()),
                    parent: None,
                    declared_opaque: false,
                    opaque: false,
                    sealed: false,
                    depth: 1,
                    fields: vec![(p.marker.clone().into(), false); 2],
                    field_name_bytes: 2 * p.marker.len(),
                    offset: 0,
                },
            )
            .unwrap();
            let mut args = p.arguments.take().unwrap();
            args[2] = Value::Symbol(crate::heap::SymbolName::from(key.as_ref()));
            p.vm.invoke(Value::Primitive(p.name), args).unwrap();
            for _ in 1..steps {
                p.vm.step(&mut None).unwrap();
            }
            assert!(matches!(
                p.vm.native_work,
                Some(PendingWork::Record(RecordWork::Type {
                    phase: TypePhase::Lookup { .. },
                    ..
                }))
            ));
            p.vm.try_collect_garbage().unwrap();
            p.recover().unwrap();
            assert_eq!(p.vm.control.record_uids.len(), 1);
            let ty = crate::records::descriptor(&p.vm, &original)
                .unwrap()
                .clone();
            assert_eq!(crate::records::make_type(&mut p.vm, ty).unwrap(), original);
        }
    }

    #[test]
    fn record_comparison_gc_restart_and_cancellation_keep_uid_intact() {
        use crate::{
            native_work::PendingWork,
            records::{RecordWork, TypePhase},
        };
        for cancel in [false, true] {
            let mut p = RecordTemporaryProbe::new(2, 257).unwrap();
            let uid =
                p.vm.control
                    .record_uids
                    .iter()
                    .find(|(k, _)| k.as_ref() == "record-probe")
                    .unwrap()
                    .1
                    .clone();
            let args = p.arguments.take().unwrap();
            let input = p.vm.roots.keep(args[5].clone()).unwrap();
            p.vm.invoke(Value::Primitive(p.name), args).unwrap();
            for _ in 0..10 {
                p.vm.step(&mut None).unwrap();
            }
            assert!(matches!(
                p.vm.native_work,
                Some(PendingWork::Record(RecordWork::Type {
                    phase: TypePhase::Compare { .. },
                    ..
                }))
            ));
            p.vm.try_collect_garbage().unwrap();
            if !cancel {
                let field =
                    p.vm.list(
                        &[
                            Value::symbol("immutable").unwrap(),
                            Value::symbol("different").unwrap(),
                        ],
                        Value::Nil,
                        true,
                    )
                    .unwrap();
                let replacement = p.vm.roots.keep(field).unwrap();
                p.vm.set_vector_ref(&input, 0, &replacement).unwrap();
                let mut steps = 0;
                let error = loop {
                    steps += 1;
                    assert!(steps < 40);
                    if let Err(error) = p.vm.step(&mut None) {
                        break error;
                    }
                };
                assert_eq!(error.message, "Incompatible nongenerative record fields");
            }
            p.recover().unwrap();
            let original =
                p.vm.control
                    .record_uids
                    .iter()
                    .find(|(k, _)| k.as_ref() == "record-probe")
                    .unwrap();
            assert_eq!(original.1, uid);
            let t = crate::records::descriptor(&p.vm, &uid).unwrap();
            assert_eq!(t.fields.len(), 257);
            assert_eq!(t.fields[0].0.as_ref(), "record-marker");
        }
    }

    #[test]
    fn record_slices_bounded_progress_gc_and_cancel_at_multiple_offsets() {
        use crate::{native_work::PendingWork, records::RecordWork};
        for kind in [9, 10, 11] {
            for offset in [1, 3, 7] {
                let mut p = RecordTemporaryProbe::new(kind, 513).unwrap();
                let before = p.heap_usage();
                p.vm.invoke(Value::Primitive(p.name), p.arguments.take().unwrap())
                    .unwrap();
                for step in 1..=offset {
                    let Some(PendingWork::Record(work)) = &p.vm.native_work else {
                        panic!("premature completion")
                    };
                    let (count, width) = match work {
                        RecordWork::Type { descriptor, .. } => (descriptor.fields.len(), 32),
                        RecordWork::Instance { fields, .. } | RecordWork::Names { fields, .. } => {
                            (fields.len(), 64)
                        }
                    };
                    assert_eq!(count, step * width);
                    if step == 1 {
                        p.assert_unpublished(before);
                    }
                    if step < offset {
                        p.vm.step(&mut None).unwrap();
                    }
                }
                p.vm.try_collect_garbage().unwrap();
                p.recover().unwrap();
                assert!(
                    !p.vm
                        .control
                        .record_uids
                        .iter()
                        .any(|(key, _)| key.as_ref() == "record-probe")
                );
            }
        }
    }

    #[test]
    fn record_slices_host_writes_restart_before_publication() {
        use crate::{native_work::PendingWork, records::RecordWork};
        for kind in [9, 10] {
            let mut p = RecordTemporaryProbe::new(kind, 257).unwrap();
            let args = p.arguments.take().unwrap();
            let input =
                p.vm.roots
                    .keep(args[if kind == 9 { 5 } else { 1 }].clone())
                    .unwrap();
            p.vm.invoke(Value::Primitive(p.name), args).unwrap();
            for _ in 0..2 {
                p.vm.step(&mut None).unwrap();
            }
            let changed = Value::symbol("changed").unwrap();
            let new_value = if kind == 9 {
                p.vm.list(
                    &[Value::symbol("mutable").unwrap(), changed.clone()],
                    Value::Nil,
                    true,
                )
                .unwrap()
            } else {
                changed.clone()
            };
            let new_root = p.vm.roots.keep(new_value).unwrap();
            let before = p.references();
            for _ in 0..2 {
                if kind == 9 {
                    p.vm.set_vector_ref(&input, 0, &new_root).unwrap();
                } else {
                    p.vm.set_pair_car(&input, &new_root).unwrap();
                }
            }
            assert_eq!(p.references(), before - usize::from(kind == 10));
            p.vm.try_collect_garbage().unwrap();
            let Some(PendingWork::Record(mut work)) = p.vm.native_work.take() else {
                panic!("missing work")
            };
            let mut rounds = 0;
            let value = loop {
                let before = p.references();
                let state = work.advance(&mut p.vm).unwrap();
                assert!(before.saturating_sub(p.references()) <= 64);
                if let Some(mut result) = state {
                    break result.pop().unwrap();
                }
                rounds += 1;
                assert!(rounds < 32);
            };
            match (&work, p.vm.heap.get(&value).unwrap()) {
                (RecordWork::Type { .. }, Object::RecordType(t)) => {
                    assert_eq!(t.fields.len(), 257);
                    let actual: usize = t.fields.iter().map(|(n, _)| n.len()).sum();
                    assert_eq!(actual, t.field_name_bytes);
                    assert_eq!(
                        t.bytes(),
                        t.name.len()
                            + t.uid.as_ref().unwrap().len()
                            + actual
                            + 257 * core::mem::size_of::<(Arc<str>, bool)>()
                    );
                    assert_eq!(t.fields[0].0.as_ref(), "changed");
                    assert!(t.fields[0].1);
                    assert_eq!(t.fields[256].0.as_ref(), "record-marker");
                }
                (RecordWork::Instance { .. }, Object::Record(_, fields)) => {
                    assert_eq!(fields.len(), 257);
                    assert_eq!(fields[0], changed);
                    assert_eq!(fields[256], Value::Symbol(p.marker.clone().into()));
                }
                _ => panic!("wrong record result"),
            }
        }
    }

    #[test]
    fn record_slices_long_invalid_specs_preserve_error_precedence() {
        for (tail, kind) in [
            (Value::Nil, ErrorKind::Assertion),
            (Value::Boolean(false), ErrorKind::Type),
        ] {
            let mut p = RecordTemporaryProbe::new(1, 257).unwrap();
            let args = p.arguments.as_mut().unwrap();
            let invalid =
                p.vm.list(&vec![Value::Boolean(true); 257], tail, true)
                    .unwrap();
            p.vm.heap.set_vector_element(&args[5], 0, invalid).unwrap();
            p.vm.invoke(Value::Primitive(p.name), p.arguments.take().unwrap())
                .unwrap();
            for _ in 0..3 {
                p.vm.try_collect_garbage().unwrap();
                p.vm.step(&mut None).unwrap();
                assert!(p.vm.native_work.is_some());
            }
            assert_eq!(p.vm.step(&mut None).unwrap_err().kind, kind);
            p.recover().unwrap();
        }
    }

    #[test]
    fn record_temporaries_nested_errors_gc_and_uid_identity_keep_language_costs() {
        let mut expected_cost = None;
        for slice in [1, 64] {
            let mut vm = Vm::default();
            vm.eval("(define (copies n v) (let loop ((n n) (xs '())) (if (= n 0) xs (loop (- n 1) (cons v xs))))) (define tags (make-vector 257 '(mutable value))) (define t (make-record-type-descriptor 'large #f 'record-roundtrip #f #f tags)) (define make (record-constructor (make-record-constructor-descriptor t #f #f))) (define obj (apply make (copies 257 (list 42)))) (define names (record-type-field-names t)) (define broken (make-vector 257 '(mutable value))) (vector-set! broken 256 '(invalid))").unwrap();
            vm.start("(begin (vector-set! names 0 'changed) (guard (outer (else (guard (inner (else (list (eq? t (make-record-type-descriptor 'large #f 'record-roundtrip #f #f tags)) (eq? (vector-ref (record-type-field-names t) 0) 'value) (car ((record-accessor t 256) obj))))) (make-record-type-descriptor 'large #f 'record-roundtrip #t #f tags)))) (make-record-type-descriptor 'broken #f #f #f #f broken)))").unwrap();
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
            assert_eq!(result.values, ["(#t #t 42)"]);
            if let Some(cost) = expected_cost {
                assert_eq!(result.statistics.instructions, cost);
            } else {
                expected_cost = Some(result.statistics.instructions);
            }
            assert_eq!(
                vm.eval("(car ((record-accessor t 256) obj))")
                    .unwrap()
                    .values,
                ["42"]
            );
        }
    }
    #[test]
    fn record_temporaries_failures_and_uid_reuse_retain_wide_payloads() {
        let mut failures = Vec::new();
        for kind in 0..8 {
            let mut probe = RecordTemporaryProbe::new(kind, 4096).unwrap();
            let before = probe.references();
            let outcome = probe.perform();
            if kind == 2 {
                outcome.unwrap();
            } else {
                assert_eq!(
                    outcome.unwrap_err().kind,
                    if matches!(kind, 4 | 6 | 7) {
                        ErrorKind::Resource
                    } else {
                        ErrorKind::Assertion
                    },
                    "kind {kind}"
                );
            }
            let retained = probe.references().saturating_sub(before);
            if matches!(kind, 4 | 6 | 7) {
                let prelude = match kind {
                    4 => 2 * 4096 * 48,
                    6 => 4096 * 48,
                    _ => 0,
                };
                assert_eq!(
                    probe
                        .vm
                        .heap
                        .budget
                        .as_ref()
                        .unwrap()
                        .usage()
                        .allocation_bytes,
                    prelude + 1
                );
            }
            if kind == 1 {
                // A malformed list is traversed in full but retains only two symbols.
                assert_eq!(retained, 2);
            } else if retained < if kind == 0 { 4095 } else { 4096 } {
                failures.push((kind, retained));
            }
            let instructions = probe.vm.stats.instructions;
            let mut done = false;
            for _ in 0..1000 {
                let before = probe.references();
                done = probe.advance().unwrap();
                assert!(before - probe.references() <= 64, "kind {kind}");
                assert_eq!(probe.vm.stats.instructions, instructions);
                if done {
                    break;
                }
            }
            assert!(done);
            probe.recover().unwrap();
        }
        assert!(
            failures.is_empty(),
            "premature temporary releases: {failures:?}"
        );
    }
    #[test]
    fn record_temporaries_gc_retires_descriptor_fields_in_bounded_steps() {
        let mut heap = crate::heap::Heap::new(100, 8 << 20);
        let marker: Arc<str> = Arc::from("field");
        heap.alloc(Object::RecordType(RecordType {
            name: crate::heap::SymbolName::from("type"),
            parent: None,
            uid: None,
            sealed: false,
            opaque: false,
            declared_opaque: false,
            depth: 1,
            fields: vec![(marker.clone().into(), false); 4096],
            field_name_bytes: marker.len() * 4096,
            offset: 0,
        }))
        .unwrap();
        let charged = heap.bytes;
        heap.begin_collection(
            crate::gc_work::Worklist::new(),
            crate::gc_work::Worklist::new(),
            0,
            None,
        )
        .unwrap();
        let mut complete = false;
        let mut interrupted = false;
        for _ in 0..10000 {
            let before = Arc::strong_count(&marker);
            let state = heap.advance_collection(&[], 1, None).unwrap();
            assert!(before - Arc::strong_count(&marker) <= 64);
            let remaining = Arc::strong_count(&marker);
            if remaining > 1 {
                assert_eq!(heap.live, 1);
                assert_eq!(heap.bytes, charged);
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
                assert_eq!(Arc::strong_count(&marker), remaining);
                heap.discard_collection();
                heap.begin_collection(
                    crate::gc_work::Worklist::new(),
                    crate::gc_work::Worklist::new(),
                    0,
                    None,
                )
                .unwrap();
                interrupted = true;
            }
            if state == crate::heap::CollectionProgress::Complete {
                complete = true;
                break;
            }
        }
        assert!(complete);
        assert!(interrupted);
        heap.finish_collection().unwrap();
        assert_eq!(Arc::strong_count(&marker), 1);
    }
}
