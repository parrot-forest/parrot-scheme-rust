//! Real environment publication and collection boundaries with wide import metadata.
use super::Vm;
use crate::{
    ErrorKind, Result,
    libraries::{self, Binding, Imports, Phases},
};
use alloc::{format, vec, vec::Vec};
use num_bigint::BigInt;
use triomphe::Arc;

pub(crate) fn wide_imports(width: usize) -> (libraries::SharedImports, Arc<Vec<BigInt>>) {
    let phases = Arc::new(vec![BigInt::from(7)]);
    let mut imports = Imports::new();
    for i in 0..width {
        imports
            .try_insert(
                format!("v{i:05}"),
                Binding {
                    canonical: format!("v{i:05}"),
                    syntax: false,
                    phases: Phases::Levels(phases.clone()),
                },
            )
            .unwrap();
    }
    (libraries::share_imports(imports).unwrap(), phases)
}

pub struct EnvironmentPublicationProbe {
    vm: Vm,
    kind: u8,
    imports: Option<libraries::SharedImports>,
    table: Imports,
    phases: Arc<Vec<BigInt>>,
}
impl EnvironmentPublicationProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 2 && width > 2);
        let mut vm = Vm::default();
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let (imports, phases) = wide_imports(width);
        let (imports, table) = if kind == 0 {
            vm.heap.prepare_vector_allocation_probe()?;
            (Some(imports), Imports::new())
        } else {
            (
                None,
                triomphe::UniqueArc::into_inner(
                    Arc::into_unique(imports).expect("unique probe table"),
                ),
            )
        };
        Ok(Self {
            vm,
            kind,
            imports,
            table,
            phases,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        if self.kind == 0 {
            crate::evaluation::environment_result(&mut self.vm, self.imports.take().unwrap())
                .map(|_| ())
        } else {
            let imports = libraries::share_imports_retained(&mut self.table)?;
            self.vm.retire_evaluation_imports(imports);
            Ok(())
        }
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.phases)
    }
    pub fn table_len(&self) -> usize {
        self.table.len()
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn advance(&mut self) -> Result<bool> {
        if !self.table.is_empty() {
            self.vm
                .retire_evaluation_table(core::mem::take(&mut self.table));
        }
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(feature = "test-support")]
pub struct ReportEnvironmentProbe {
    vm: Vm,
    arguments: Vec<crate::heap::Value>,
    name: &'static str,
}
#[cfg(feature = "test-support")]
impl ReportEnvironmentProbe {
    pub fn new(restricted: bool, syntax_only: bool) -> Result<Self> {
        let selection = if restricted {
            crate::LibrarySet::only(&["eval", "r5rs", "mutable-pairs", "mutable-strings"])?
        } else {
            crate::LibrarySet::default()
        };
        let mut vm = Vm::with_libraries(crate::Limits::default(), selection)?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let version = vm.num(crate::Number::integer(5))?;
        vm.heap.prepare_vector_allocation_probe()?;
        Ok(Self {
            vm,
            arguments: vec![version],
            name: if syntax_only {
                "null-environment"
            } else {
                "scheme-report-environment"
            },
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        crate::evaluation::call_retained(&mut self.vm, self.name, &self.arguments).map(|_| ())
    }
    pub fn heap_usage(&self) -> (usize, usize) {
        (self.vm.heap.live, self.vm.heap.bytes)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(feature = "test-support")]
pub struct CompiledEnvironmentProbe {
    vm: Vm,
    program: Option<crate::compiler::Program>,
    user_library: bool,
}
#[cfg(feature = "test-support")]
impl CompiledEnvironmentProbe {
    pub fn new(user_library: bool) -> Result<Self> {
        let mut vm = Vm::default();
        vm.add_library_source_named("compiled-environment.sls", "(library (compiled environment) (export next) (import (rnrs base)) (define n 40) (define (next) (set! n (+ n 1)) n))")?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let mut expansion = vm.expansion.take_for_compilation();
        let limits = vm.limits.clone();
        let program = crate::compiler::compile_environment(
            vec![crate::Datum::list(if user_library {
                vec![
                    crate::Datum::symbol("compiled"),
                    crate::Datum::symbol("environment"),
                ]
            } else {
                vec![crate::Datum::symbol("rnrs"), crate::Datum::symbol("base")]
            })],
            &limits,
            vm.realm.clone(),
            &mut expansion,
            Some(&mut vm),
        );
        vm.expansion = expansion;
        let program = program?;
        vm.heap.prepare_vector_allocation_probe()?;
        Ok(Self {
            vm,
            program: Some(program),
            user_library,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        crate::evaluation::compiled_environment_result(&mut self.vm, self.program.take().unwrap())
            .map(|_| ())
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        if self.user_library {
            assert_eq!(
                self.vm
                    .eval("(eval '(next) (environment '(compiled environment)))")?
                    .values,
                ["41"]
            );
            assert_eq!(
                self.vm
                    .eval("(eval '(next) (environment '(compiled environment)))")?
                    .values,
                ["42"]
            );
        } else {
            assert_eq!(
                self.vm
                    .eval("(eval '(+ 20 22) (environment '(rnrs base)))")?
                    .values,
                ["42"]
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_publication_heap_failure_retains_unique_imports_until_maintenance() {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        vm.start("kept").unwrap();
        vm.clear_frames();
        vm.drain_execution_retirement(None).unwrap();
        let (imports, phases) = wide_imports(4096);
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        vm.attach_budget(Some(budget));
        let before = (vm.heap.live, vm.heap.bytes);
        let failure = match crate::evaluation::environment_result(&mut vm, imports) {
            Err(failure) => failure,
            Ok(_) => panic!("publication was accepted"),
        };
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert_eq!((vm.heap.live, vm.heap.bytes), before);
        assert_eq!(
            Arc::strong_count(&phases),
            4097,
            "unique imports were dropped during rejection"
        );
        let instructions = vm.stats.instructions;
        let mut done = false;
        for _ in 0..1000 {
            let count = Arc::strong_count(&phases);
            done = vm.advance_execution_retirement(None).unwrap();
            assert!(count - Arc::strong_count(&phases) <= 64);
            assert_eq!(vm.stats.instructions, instructions);
            if done {
                break;
            }
        }
        assert!(done);
        assert_eq!(Arc::strong_count(&phases), 1);
        vm.attach_budget(None);
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    #[test]
    fn environment_publication_reports_and_user_initialization_preserve_semantics_and_slice_costs()
    {
        for restricted in [false, true] {
            let mut expected_cost = None;
            for slice in [1, 64] {
                let libraries = if restricted {
                    crate::LibrarySet::only(&["eval", "r5rs", "mutable-pairs", "mutable-strings"])
                        .unwrap()
                } else {
                    crate::LibrarySet::default()
                };
                let mut vm = Vm::with_libraries(crate::Limits::default(), libraries).unwrap();
                vm.add_library_source_named(
                    "environment-counter.sls",
                    r#"
                    (library (environment counter) (export next) (import (rnrs base))
                        (define count 40)
                        (define (next) (set! count (+ count 1)) count))
                "#,
                )
                .unwrap();
                vm.enable_interaction().unwrap();
                vm.start(
                    r#"
                    (let* ((r (scheme-report-environment 5))
                           (n (null-environment 5))
                           (first (environment '(environment counter)))
                           (second (environment '(environment counter))))
                      (list (eval '(+ 20 22) r)
                            ((eval '(lambda (x) x) n) 7)
                            (eval '(let ((p (list 1))) (set-car! p 9) p) r)
                            (eval '(next) first)
                            (eval '(next) second)
                            (eval '(next) first)))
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
                        _ => panic!("unexpected async wait"),
                    }
                };
                assert_eq!(result.values, ["(42 7 (9) 41 42 43)"]);
                if let Some(cost) = expected_cost {
                    assert_eq!(result.statistics.instructions, cost);
                } else {
                    expected_cost = Some(result.statistics.instructions);
                }
                assert_eq!(
                    vm.eval("(eval '(next) (environment '(environment counter)))")
                        .unwrap()
                        .values,
                    ["44"]
                );
            }
        }
    }

    #[test]
    fn environment_publication_arguments_and_numeric_budget_preserve_error_order() {
        let mut vm = Vm::default();
        vm.start("42").unwrap();
        vm.clear_frames();
        vm.drain_execution_retirement(None).unwrap();
        let version = vm.num(crate::Number::integer(4)).unwrap();
        for name in ["scheme-report-environment", "null-environment"] {
            assert_eq!(
                crate::evaluation::call_retained(&mut vm, name, core::slice::from_ref(&version))
                    .err()
                    .unwrap()
                    .kind,
                ErrorKind::Assertion
            );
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
        for name in ["scheme-report-environment", "null-environment"] {
            assert_eq!(
                crate::evaluation::call_retained(&mut vm, name, &[])
                    .err()
                    .unwrap()
                    .kind,
                ErrorKind::Arity
            );
            // The existing numeric copy checks its budget before the version
            // comparison. Environment publication must not change that order.
            assert_eq!(
                crate::evaluation::call_retained(&mut vm, name, core::slice::from_ref(&version))
                    .err()
                    .unwrap()
                    .kind,
                ErrorKind::Resource
            );
        }
        vm.attach_budget(None);
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[cfg(feature = "std")]
    #[test]
    fn environment_publication_shared_imports_last_owner_transfers_across_threads() {
        use crate::compiler::syntax_rules::retirement::RetiredSyntax;
        for _ in 0..32 {
            let (imports, phases) = wide_imports(4096);
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let other = imports.clone();
            let shared_barrier = barrier.clone();
            let thread = std::thread::spawn(move || {
                let mut retired = RetiredSyntax::shared_imports(other);
                shared_barrier.wait();
                retired.advance(1, 1 << 20).unwrap();
                retired
            });
            let mut retired = RetiredSyntax::shared_imports(imports);
            barrier.wait();
            retired.advance(1, 1 << 20).unwrap();
            let mut other = thread.join().unwrap();
            assert_eq!(Arc::strong_count(&phases), 4097);
            for state in [&mut retired, &mut other] {
                let mut done = false;
                for _ in 0..4096 {
                    let before = Arc::strong_count(&phases);
                    done = state.advance(64, 1 << 20).unwrap();
                    assert!(before - Arc::strong_count(&phases) <= 64);
                    if done {
                        break;
                    }
                }
                assert!(done);
            }
            assert_eq!(Arc::strong_count(&phases), 1);
        }
    }

    #[test]
    fn environment_publication_code_and_preserve_frame_rejection_allow_same_vm_retry() {
        for reject_frame in [false, true] {
            let mut vm = Vm::default();
            vm.add_library_source_named("frame-environment.sls", "(library (frame environment) (export next) (import (rnrs base)) (define n 40) (define (next) (set! n (+ n 1)) n))").unwrap();
            vm.enable_interaction().unwrap();
            vm.eval("(define spec '(frame environment)) (define kept 42)")
                .unwrap();
            let specification = vm.lookup(&vm.global, "spec").unwrap();
            vm.start("kept").unwrap();
            vm.clear_frames();
            vm.drain_execution_retirement(None).unwrap();
            let limits = vm.limits.clone();
            let installed = vm.installed_instructions;
            if reject_frame {
                vm.limits.frames = 0;
            } else {
                vm.limits.code_instructions = installed;
            }
            let failure = vm
                .invoke(
                    crate::heap::Value::Primitive("environment"),
                    vec![specification],
                )
                .unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Resource);
            assert_eq!(
                failure.message,
                if reject_frame {
                    "Frame limit exceeded"
                } else {
                    "Retained bytecode limit exceeded"
                }
            );
            if reject_frame {
                assert!(vm.installed_instructions > installed);
            } else {
                assert_eq!(vm.installed_instructions, installed);
            }
            vm.limits = limits;
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
            assert_eq!(
                vm.eval("(eval '(next) (environment '(frame environment)))")
                    .unwrap()
                    .values,
                ["41"]
            );
            assert_eq!(
                vm.eval("(eval '(next) (environment '(frame environment)))")
                    .unwrap()
                    .values,
                ["42"]
            );
        }
    }
}
