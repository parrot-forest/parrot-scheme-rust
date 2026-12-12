#![cfg(feature = "test-support")]

use parrot_scheme_rust::{ErrorKind, Vm};

#[test]
fn relocated_instruction_arc_failure_preserves_vm_and_retries() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define saved 41)").unwrap();

    parrot_scheme_rust::test_support::fail_next_relocated_instructions_arc();
    let error = vm
        .start_named("relocation.ss", "(let-syntax ((m (lambda (s) #'42))) (m))")
        .expect_err("relocated instruction publication must be refused");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Cannot allocate installed bytecode");
    assert!(!vm.is_running());

    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
    assert_eq!(
        vm.eval("(let-syntax ((m (lambda (s) #'42))) (m))")
            .unwrap()
            .values,
        ["42"]
    );
}

#[test]
fn source_expansion_arc_failure_preserves_vm_and_retries() {
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define saved 41)").unwrap();

    parrot_scheme_rust::test_support::fail_next_source_expansion_arc();
    let error = vm
        .start_named(
            "source-expansion.ss",
            "(define-syntax m (syntax-rules () ((_ ) 42))) (m)",
        )
        .expect_err("source expansion publication must be refused");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Cannot retain source expansion");
    assert!(!vm.is_running());

    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
    assert_eq!(vm.eval("(m)").unwrap_err().kind, ErrorKind::Compile);
    assert_eq!(
        vm.eval("(define-syntax m (syntax-rules () ((_ ) 42))) (m)")
            .unwrap()
            .values,
        ["42"]
    );
}
