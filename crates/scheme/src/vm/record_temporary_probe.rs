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
            name: Arc::from("probe"),
            parent: None,
            uid: if nongenerative {
                Some(uid.clone())
            } else {
                None
            },
            sealed: false,
            opaque: false,
            declared_opaque: false,
            depth: 1,
            fields: vec![(marker.clone(), false); length],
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
                &vec![Value::Symbol(marker.clone()); width],
                Value::Nil,
                true,
            )?;
            ("%make-record", vec![rtd.unwrap(), fields])
        } else if matches!(kind, 7 | 11) {
            ("record-type-field-names", vec![rtd.unwrap()])
        } else {
            let field = vm.list(
                &[Value::symbol("immutable")?, Value::Symbol(marker.clone())],
                Value::Nil,
                true,
            )?;
            let mut fields = vec![field; width];
            if kind == 0 {
                fields[width - 1] = vm.list(
                    &[Value::symbol("invalid")?, Value::Symbol(marker.clone())],
                    Value::Nil,
                    true,
                )?;
            } else if kind == 1 {
                fields = vec![vm.list(
                    &vec![Value::Symbol(marker.clone()); width],
                    Value::Nil,
                    true,
                )?];
            }
            let fields = vm.heap.alloc(Object::Vector(fields, true))?;
            (
                "make-record-type-descriptor",
                vec![
                    Value::symbol("probe")?,
                    Value::Boolean(false),
                    if matches!(kind, 2 | 3 | 9) {
                        Value::Symbol(uid)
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
    pub fn perform(&mut self) -> Result<()> {
        self.vm
            .invoke(Value::Primitive(self.name), self.arguments.take().unwrap())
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
            if retained < if kind == 0 { 4095 } else { 4096 } {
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
            name: Arc::from("type"),
            parent: None,
            uid: None,
            sealed: false,
            opaque: false,
            declared_opaque: false,
            depth: 1,
            fields: vec![(marker.clone(), false); 4096],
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
