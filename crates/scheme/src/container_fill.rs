use crate::{
    Error, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
    primitives::Action,
};
use alloc::vec::Vec;

const CHUNK: usize = 256;

#[test]
fn measure_mutable_fill_dispatch() {
    use crate::{ResourceLimits, RunState, resources::ResourceBudget};
    for (name, init, value) in [
        ("vector-fill!", "(make-vector 4096 #f)", "#t"),
        ("string-fill!", "(make-string 4096 #\\a)", "#\\z"),
        ("bytevector-fill!", "(make-bytevector 4096 0)", "-1"),
    ] {
        let mut vm = Vm::default();
        vm.eval(&alloc::format!("(define target {init})")).unwrap();
        vm.start(&alloc::format!("({name} target {value})"))
            .unwrap();
        let op = alloc::format!("CALL {name}");
        for _ in 0..100 {
            if vm.debug_event().operation == op {
                break;
            }
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
        }
        assert_eq!(vm.debug_event().operation, op);
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits::default()).unwrap(),
        ));
        let mut consumed = 0;
        let mut max_step = 0;
        let mut steps = 0;
        for _ in 0..128 {
            let _ = vm.run_language_slice_for_test(1).unwrap();
            steps += 1;
            let now = vm.resources().work_units;
            max_step = max_step.max(now - consumed);
            consumed = now;
            if vm.native_work.is_none() {
                break;
            }
        }
        #[cfg(feature = "std")]
        std::println!("{name} steps={steps} max_step={max_step} work={consumed}");
        assert_eq!(steps, 16);
        assert!(max_step <= CHUNK as u64 + 3);
        assert_eq!(
            consumed,
            4096 + 16 + if name == "bytevector-fill!" { 2 } else { 0 }
        );
        assert!(vm.native_work.is_none());
    }
}

#[test]
fn mutable_fill_cancellation_budget_gc_and_aliases() {
    use crate::{ErrorKind, ResourceLimits, RunState, resources::ResourceBudget};
    for (name, init, value, first, last, old, new) in [
        (
            "vector-fill!",
            "(make-vector 1025 #f)",
            "(list 42)",
            "(vector-ref target 0)",
            "(vector-ref alias 1024)",
            "(#t #f #f)",
            "(#t (42) (42))",
        ),
        (
            "string-fill!",
            "(make-string 1025 #\\a)",
            "#\\z",
            "(char->integer (string-ref target 0))",
            "(char->integer (string-ref alias 1024))",
            "(#t 97 97)",
            "(#t 122 122)",
        ),
        (
            "bytevector-fill!",
            "(make-bytevector 1025 0)",
            "-1",
            "(bytevector-u8-ref target 0)",
            "(bytevector-u8-ref alias 1024)",
            "(#t 0 0)",
            "(#t 255 255)",
        ),
    ] {
        for failure in [Some(ErrorKind::Cancelled), Some(ErrorKind::Resource), None] {
            let mut vm = Vm::default();
            vm.eval(&alloc::format!(
                "(define target {init})(define alias target)"
            ))
            .unwrap();
            let change = alloc::format!("({name} target {value})");
            let read = alloc::format!("(list (eq? target alias) {first} {last})");
            vm.start(&change).unwrap();
            for _ in 0..128 {
                assert!(matches!(
                    vm.run_language_slice_for_test(1).unwrap(),
                    RunState::Yielded
                ));
                if vm.native_work.as_ref().is_some_and(|p| p.name() == name) {
                    break;
                }
            }
            assert_eq!(vm.native_work.as_ref().unwrap().name(), name);
            vm.try_collect_garbage().unwrap();
            if let Some(kind) = failure {
                if kind == ErrorKind::Cancelled {
                    vm.cancel();
                } else {
                    vm.attach_budget(Some(
                        ResourceBudget::new(ResourceLimits {
                            work_units: 20,
                            ..ResourceLimits::default()
                        })
                        .unwrap(),
                    ));
                }
                assert_eq!(vm.run_language_slice_for_test(1).unwrap_err().kind, kind);
                vm.attach_budget(None);
                assert_eq!(vm.eval(&read).unwrap().values, [old]);
                vm.eval(&change).unwrap();
            } else {
                for _ in 0..256 {
                    if matches!(
                        vm.run_language_slice_for_test(1).unwrap(),
                        RunState::Complete(_)
                    ) {
                        break;
                    }
                }
                assert!(!vm.is_running());
            }
            assert_eq!(vm.eval(&read).unwrap().values, [new]);
        }
    }
}

pub(crate) enum Mutation {
    Vector(Value),
    String(char),
    Bytevector(u8),
}

pub(crate) struct Fill<T> {
    values: Vec<T>,
    len: usize,
    fill: T,
}

impl<T: Clone> Fill<T> {
    fn new(vm: &Vm, len: usize, fill: T) -> Result<Self> {
        vm.charge_work(len as u64)?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(len)
            .map_err(|_| Error::allocation_failed("Container buffer allocation failed"))?;
        Ok(Self { values, len, fill })
    }

    fn advance(&mut self) -> bool {
        let end = self.values.len().saturating_add(CHUNK).min(self.len);
        self.values.resize(end, self.fill.clone());
        end == self.len
    }
}

pub(crate) enum ContainerFill {
    InPlace {
        target: Value,
        fill: Mutation,
        remaining: usize,
    },
    Vector(Fill<Value>),
    String(Fill<char>),
    Bytevector(Fill<u8>),
}

impl ContainerFill {
    pub(crate) fn mutate(
        vm: &mut Vm,
        target: &Value,
        fill: Mutation,
        len: usize,
    ) -> Result<Action> {
        let work = Self::InPlace {
            target: target.clone(),
            fill,
            remaining: len,
        };
        vm.start_native_work(PendingWork::Container(work), true)
    }
    pub(crate) fn retire_step(&mut self) -> bool {
        if let Self::Vector(work) = self {
            crate::native_work::retire_vector(&mut work.values)
        } else {
            true
        }
    }

    pub(crate) fn vector(vm: &mut Vm, len: usize, fill: Value) -> Result<Action> {
        vm.check_vector_allocation(len)?;
        Self::Vector(Fill::new(vm, len, fill)?).start(vm, len)
    }

    pub(crate) fn string(vm: &mut Vm, len: usize, fill: char) -> Result<Action> {
        vm.check_allocation(len, core::mem::size_of::<char>())?;
        Self::String(Fill::new(vm, len, fill)?).start(vm, len)
    }

    pub(crate) fn bytevector(vm: &mut Vm, len: usize, fill: u8) -> Result<Action> {
        vm.check_allocation(len, 1)?;
        Self::Bytevector(Fill::new(vm, len, fill)?).start(vm, len)
    }

    fn start(self, vm: &mut Vm, len: usize) -> Result<Action> {
        if len > CHUNK && vm.is_running() {
            return Ok(Action::Work(PendingWork::Container(self)));
        }
        vm.start_native_work(PendingWork::Container(self), false)
    }

    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::InPlace { fill, .. } => match fill {
                Mutation::Vector(_) => "vector-fill!",
                Mutation::String(_) => "string-fill!",
                Mutation::Bytevector(_) => "bytevector-fill!",
            },
            Self::Vector(_) => "make-vector",
            Self::String(_) => "make-string",
            Self::Bytevector(_) => "make-bytevector",
        }
    }

    pub(crate) fn roots(&self, roots: &mut impl crate::gc_work::TraceSink<Value>) {
        if let Self::InPlace { target, fill, .. } = self {
            roots.push(target.clone());
            if let Mutation::Vector(value) = fill {
                roots.push(value.clone());
            }
        }
        // All initialized vector slots refer to the same fill value.
        if let Self::Vector(work) = self {
            roots.push(work.fill.clone());
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        vm.charge_work(0)?;
        let object = match self {
            Self::InPlace {
                target,
                fill,
                remaining,
            } => {
                // Finish all fallible checks before changing any aliased payload.
                // Vectors publish a uniform value before retiring old symbols in pages.
                let n = (*remaining).min(CHUNK);
                for _ in 0..n {
                    vm.charge_work(1)?;
                }
                *remaining -= n;
                if *remaining != 0 {
                    return Ok(None);
                }
                match fill {
                    Mutation::Vector(value) => vm.heap.commit_vector_fill(target, value.clone())?,
                    Mutation::String(value) => {
                        if let Some(first) = vm.heap.writable_chars(target)?.first_mut() {
                            *first = *value;
                            vm.heap.commit_scalar_fill(target)?;
                        }
                    }
                    Mutation::Bytevector(value) => {
                        if let Some(first) = vm.heap.writable_bytes(target)?.first_mut() {
                            *first = *value;
                            vm.heap.commit_scalar_fill(target)?;
                        }
                    }
                }
                return Ok(Some(Value::Unspecified));
            }
            Self::Vector(work) => {
                return if work.advance() {
                    vm.heap.alloc_vector(&mut work.values, true).map(Some)
                } else {
                    Ok(None)
                };
            }
            Self::String(work) => work
                .advance()
                .then(|| Object::String(core::mem::take(&mut work.values), true)),
            Self::Bytevector(work) => work
                .advance()
                .then(|| Object::Bytevector(core::mem::take(&mut work.values), true)),
        };
        object.map(|value| vm.heap.alloc(value)).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, RunState, Vm};
    #[test]
    fn managed_vector_fill_rejection_keeps_completed_output_for_retirement() {
        let mut vm = Vm::default();
        let marker = triomphe::Arc::<str>::from("retained-fill");
        let mut work = ContainerFill::Vector(
            Fill::new(&vm, 4096, Value::Symbol(marker.clone().into())).unwrap(),
        );
        for _ in 0..15 {
            assert!(work.advance(&mut vm).unwrap().is_none());
        }
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        vm.attach_budget(Some(budget));
        for _ in 0..2 {
            assert_eq!(work.advance(&mut vm).unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(
                triomphe::Arc::strong_count(&marker),
                4098,
                "heap rejection dropped fill output"
            );
        }
        while !work.retire_step() {}
        assert_eq!(triomphe::Arc::strong_count(&marker), 2);
        drop(work);
        vm.attach_budget(None);
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    fn reach_fill(vm: &mut Vm, source: &str, name: &str) {
        vm.start(source).unwrap();
        for _ in 0..120 {
            if vm
                .native_work
                .as_ref()
                .is_some_and(|work| work.name() == name)
            {
                return;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("{name} did not yield while filling");
    }

    #[test]
    fn each_slice_fills_at_most_256_slots_and_preserves_mutable_aliases() {
        for (name, source, expected) in [
            (
                "make-vector",
                "(let ((v (make-vector 513 (list 41)))) (set-car! (vector-ref v 512) 42) (car (vector-ref v 0)))",
                "42",
            ),
            (
                "make-string",
                r"(let ((s (make-string 513 #\x1F642))) (string-set! s 0 #\x) (list (string-length s) (char->integer (string-ref s 512))))",
                "(513 128578)",
            ),
            (
                "make-bytevector",
                "(let ((b (make-bytevector 513 -1))) (bytevector-u8-set! b 0 1) (list (bytevector-u8-ref b 0) (bytevector-u8-ref b 512)))",
                "(1 255)",
            ),
        ] {
            let mut vm = Vm::default();
            reach_fill(&mut vm, source, name);
            for i in 1..=3 {
                vm.try_collect_garbage().unwrap();
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                assert_eq!(vm.native_work.is_some(), i < 3);
            }
            loop {
                if let RunState::Complete(result) = vm.run_slice(100).unwrap() {
                    assert_eq!(result.values, [expected]);
                    break;
                }
            }
        }
    }

    #[test]
    fn cancellation_drops_partial_buffers_and_allows_same_vm_retry() {
        for (name, fill) in [
            ("make-vector", "(list 42)"),
            ("make-string", "#\\a"),
            ("make-bytevector", "42"),
        ] {
            let mut vm = Vm::default();
            vm.eval("(define dst 'keep)").unwrap();
            let source = alloc::format!("(set! dst ({name} 257 {fill}))");
            reach_fill(&mut vm, &source, name);
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert!(vm.native_work.is_none());
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("dst").unwrap().values, ["keep"]);
            vm.eval(&source).unwrap();
        }
    }

    #[test]
    fn single_chunk_stays_inline_including_empty_and_boundary_cases() {
        for size in [0, 1, 255, 256] {
            let mut vm = Vm::default();
            vm.start(&alloc::format!("(list (vector-length (make-vector {size})) (string-length (make-string {size})) (bytevector-length (make-bytevector {size})))")).unwrap();
            loop {
                assert!(vm.native_work.is_none());
                if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                    assert_eq!(result.values, [alloc::format!("({size} {size} {size})")]);
                    break;
                }
            }
        }
    }
}
