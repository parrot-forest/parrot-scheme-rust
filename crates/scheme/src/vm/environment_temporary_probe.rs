//! Dynamic datum conversion and import input ownership at real failure exits.
use super::Vm;
use crate::{
    ErrorKind, Result,
    compiler::syntax_rules::retirement::RetiredSyntax,
    heap::{Object, Value},
};
use alloc::vec;

pub struct EnvironmentTemporaryProbe {
    vm: Vm,
    source: Value,
    result: Option<RetiredSyntax>,
}
impl EnvironmentTemporaryProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 4 && width > 1);
        let mut vm = Vm::default();
        vm.start("42")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let text = vm.heap.alloc(Object::String(vec!['x'; 37], false))?;
        let wide = vm
            .heap
            .alloc(Object::Vector(vec![text.clone(); width].into(), false))?;
        let source = match kind {
            0 => wide,
            1 => vm.list(&vec![text; width], Value::Nil, false)?,
            2 => vm.list(core::slice::from_ref(&wide), wide.clone(), false)?,
            _ => {
                let inner = vm.list(core::slice::from_ref(&wide), wide.clone(), false)?;
                vm.heap
                    .alloc(Object::Vector(vec![inner; 3].into(), false))?
            }
        };
        Ok(Self {
            vm,
            source,
            result: None,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        self.result = Some(RetiredSyntax::runtime(self.vm.export_eval(&self.source)?));
        Ok(())
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("42")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        ErrorKind,
        heap::{Object, Value},
        vm::Vm,
    };
    use alloc::vec;

    #[test]
    fn environment_temporaries_export_failure_keeps_partial_trees_until_maintenance() {
        for kind in 0..4 {
            let mut vm = Vm::default();
            vm.start("42").unwrap();
            vm.clear_frames();
            vm.drain_execution_retirement(None).unwrap();
            let text = vm.heap.alloc(Object::String(vec!['x'; 37], false)).unwrap();
            let width = 4096;
            let wide = vm
                .heap
                .alloc(Object::Vector(vec![text; width].into(), false))
                .unwrap();
            let invalid = Value::Primitive("car");
            let source = match kind {
                0 => vm
                    .heap
                    .alloc(Object::Vector(vec![wide, invalid].into(), false))
                    .unwrap(),
                1 => vm.list(&[wide], invalid, false).unwrap(),
                2 => {
                    let bad = vm
                        .heap
                        .alloc(Object::Vector(vec![wide, invalid].into(), false))
                        .unwrap();
                    vm.list(&[bad], Value::Nil, false).unwrap()
                }
                _ => {
                    let pair = vm
                        .heap
                        .alloc(Object::Pair(wide.clone(), Value::Nil, true))
                        .unwrap();
                    vm.heap
                        .replace(&pair, Object::Pair(wide, pair.clone(), true))
                        .unwrap();
                    pair
                }
            };
            let failure = vm.export_eval(&source).unwrap_err();
            assert_eq!(
                failure.kind,
                if kind == 3 {
                    ErrorKind::Syntax
                } else {
                    ErrorKind::Assertion
                }
            );
            assert!(
                vm.has_execution_retirement(),
                "partial export tree discarded: kind {kind}"
            );
            let instructions = vm.stats.instructions;
            let mut turns = 0;
            while vm.has_execution_retirement() {
                turns += 1;
                assert!(turns < 100000);
                vm.advance_execution_retirement(None).unwrap();
                assert_eq!(vm.stats.instructions, instructions);
            }
            assert!(
                turns >= width / 64,
                "unbounded cleanup: kind {kind}, turns {turns}"
            );
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn environment_temporaries_completed_inputs_survive_all_exit_paths() {
        use crate::primitives::Action;
        use alloc::format;
        for kind in 0..7 {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            let held_environment = if matches!(kind, 3 | 4) {
                Some(vm.eval("(environment '(rnrs))").unwrap())
            } else {
                None
            };
            let environment = held_environment
                .as_ref()
                .map(|value| vm.roots.get(&value.objects[0]).unwrap().clone());
            let name = format!("my {}", "part ".repeat(257));
            if matches!(kind, 2 | 5) {
                vm.add_library_source(&format!(
                    "(library ({name}) (export answer) (import (rnrs)) (define answer 42))"
                ))
                .unwrap();
                vm.eval(&format!("(import (rnrs) ({name})) answer"))
                    .unwrap();
            }
            vm.start("42").unwrap();
            vm.clear_frames();
            vm.drain_execution_retirement(None).unwrap();
            let text = vm.heap.alloc(Object::String(vec!['x'; 37], false)).unwrap();
            let wide = vm
                .heap
                .alloc(Object::Vector(vec![text; 4096].into(), false))
                .unwrap();
            let (procedure, args) = match kind {
                0 => ("environment", vec![wide, Value::Primitive("car")]),
                1 => ("environment", vec![wide]),
                2 | 5 => {
                    let mut parts = vec![Value::symbol("my").unwrap()];
                    parts.extend((0..257).map(|_| Value::symbol("part").unwrap()));
                    let spec = vm.list(&parts, Value::Nil, false).unwrap();
                    ("environment", vec![spec])
                }
                3 => {
                    let expression = vm
                        .list(&[Value::symbol("quote").unwrap(), wide], Value::Nil, false)
                        .unwrap();
                    ("eval", vec![expression, environment.unwrap()])
                }
                4 => {
                    let expression = vm
                        .list(
                            &[Value::symbol("set!").unwrap(), Value::Boolean(false), wide],
                            Value::Nil,
                            false,
                        )
                        .unwrap();
                    ("eval", vec![expression, environment.unwrap()])
                }
                _ => {
                    let library = vm
                        .list(&[Value::symbol("rnrs").unwrap()], Value::Nil, false)
                        .unwrap();
                    let mut parts = vec![Value::symbol("only").unwrap(), library];
                    parts.extend((0..4096).map(|_| Value::symbol("+").unwrap()));
                    let spec = vm.list(&parts, Value::Nil, false).unwrap();
                    ("environment", vec![spec])
                }
            };
            if kind == 5 {
                vm.limits.syntax_nodes = 0;
            }
            let result = crate::evaluation::call_retained(&mut vm, procedure, &args);
            match (kind, result) {
                (0, Err(error)) => assert_eq!(error.kind, ErrorKind::Assertion),
                (1, Err(error)) => assert_eq!(error.kind, ErrorKind::Library),
                (5, Err(error)) => assert_eq!(error.kind, ErrorKind::Resource),
                (2, Ok(Action::Return(_)))
                | (3, Ok(Action::Apply(..)))
                | (4, Ok(Action::RaiseCoded(_, ErrorKind::Syntax)))
                | (6, Ok(Action::Initialize(..))) => (),
                (_, Err(error)) => panic!("unexpected evaluation error kind {kind}: {error:?}"),
                (2, Ok(Action::Initialize(..))) => panic!("library was not cached"),
                _ => panic!("unexpected evaluation result: kind {kind}"),
            }
            assert!(
                vm.has_execution_retirement(),
                "completed input discarded: kind {kind}"
            );
            let mut turns = 0;
            while vm.has_execution_retirement() {
                vm.advance_execution_retirement(None).unwrap();
                turns += 1;
                assert!(turns < 100000);
            }
            assert!(
                turns
                    >= if matches!(kind, 2 | 5) {
                        257 / 64
                    } else {
                        4096 / 64
                    }
            );
            vm.limits.syntax_nodes = crate::Limits::default().syntax_nodes;
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
}

pub struct EnvironmentInputProbe {
    vm: Vm,
    arguments: Option<super::Bundle>,
    specs: Option<alloc::vec::Vec<crate::Datum>>,
}
impl EnvironmentInputProbe {
    pub fn diagnostic_failed(failure: &crate::Error) -> bool {
        failure.diagnostic_allocation_failed
    }
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 2);
        let mut vm = Vm::default();
        vm.start("42")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let (arguments, specs) = if kind == 0 {
            let text = vm.heap.alloc(Object::String(vec!['x'; 37], false))?;
            let wide = vm
                .heap
                .alloc(Object::Vector(vec![text; width].into(), false))?;
            (Some(vec![wide, Value::Primitive("car")]), None)
        } else {
            (
                None,
                Some(vec![crate::Datum::Vector(vec![
                    crate::Datum::String(
                        "x".repeat(37)
                    );
                    width
                ])]),
            )
        };
        Ok(Self {
            vm,
            arguments,
            specs,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        if let Some(arguments) = self.arguments.take() {
            return crate::evaluation::call_retained(&mut self.vm, "environment", &arguments)
                .map(|_| ());
        }
        let mut expansion = self.vm.expansion.take_for_compilation();
        let limits = self.vm.limits.clone();
        let realm = self.vm.realm.clone();
        let result = crate::compiler::compile_environment(
            self.specs.take().unwrap(),
            &limits,
            realm,
            &mut expansion,
            Some(&mut self.vm),
        );
        self.vm.expansion = expansion;
        result.map(|_| ())
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("42")?.values, ["42"]);
        Ok(())
    }
}
impl Drop for EnvironmentInputProbe {
    fn drop(&mut self) {
        if let Some(specs) = self.specs.take() {
            drop(RetiredSyntax::runtime(crate::Datum::Vector(specs)));
        }
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn environment_temporaries_nested_eval_guard_and_gc_preserve_costs() {
        let mut instructions = None;
        for slice in [1, 64] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define scope (environment '(rnrs))) (define bad (list 'set! #f (make-vector 257 \"owned\")))").unwrap();
            vm.start("(guard (outer (else (eval '(let-syntax ((answer (lambda (stx) (datum->syntax #'answer 42)))) (answer)) scope))) (eval bad scope))").unwrap();
            let mut steps = 0;
            let result = loop {
                steps += 1;
                assert!(steps < 100000);
                if steps % 97 == 0 {
                    vm.try_collect_garbage().unwrap();
                }
                if let crate::RunState::Complete(result) = vm.run_slice(slice).unwrap() {
                    break result;
                }
            };
            assert_eq!(result.values, ["42"]);
            if let Some(expected) = instructions {
                assert_eq!(result.statistics.instructions, expected);
            } else {
                instructions = Some(result.statistics.instructions);
            }
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
    #[test]
    fn environment_temporaries_workspace_denial_and_cancellation_preserve_ownership() {
        let mut probe = EnvironmentTemporaryProbe::new(0, 4096).unwrap();
        // Retire a successful complete tree as the eval caller would.
        let input = probe.vm.export_eval(&probe.source).unwrap();
        probe.vm.retire_evaluation_input(input);
        let before = probe.vm.stats.instructions;
        // Isolate the physical cleanup ceiling from cumulative allocations.
        probe.vm.attach_budget(None);
        let size =
            probe.vm.limits.heap_bytes - probe.vm.heap.bytes - core::mem::size_of::<Object>();
        let filler = probe
            .vm
            .heap
            .alloc(Object::Bytevector(vec![0; size], true))
            .unwrap();
        let full = probe.vm.heap.bytes;
        let error = probe.advance().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(probe.vm.has_execution_retirement());
        assert_eq!(probe.vm.stats.instructions, before);
        assert_eq!(probe.vm.heap.bytes, full);
        probe
            .vm
            .heap
            .replace(&filler, Object::Bytevector(alloc::vec::Vec::new(), true))
            .unwrap();
        probe.vm.cancel();
        assert_eq!(
            probe.vm.run_slice(1).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        probe.vm.try_collect_garbage().unwrap();
        assert_eq!(probe.vm.eval("42").unwrap().values, ["42"]);
    }
}
