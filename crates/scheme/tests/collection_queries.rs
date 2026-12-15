#![allow(dead_code)]
include!("fixtures/heap_allocation_probe.rs");
use parrot_scheme_rust::LibrarySet;

fn exercise<T: std::fmt::Debug + Eq>(
    query: impl Fn() -> parrot_scheme_rust::Result<T>,
    expected: T,
    requests: usize,
) {
    for persistent in [false, true] {
        for deny in 0..=requests {
            PERSISTENT.store(persistent, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(deny, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = query();
            ACTIVE.store(false, Ordering::Relaxed);
            if deny == 0 {
                assert_eq!(result.unwrap(), expected);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), requests);
            } else {
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
                assert_eq!(query().unwrap(), expected);
            }
        }
    }
}
#[test]
fn collection_queries_preserve_names_after_each_allocation_denial() {
    limit_injection_to_current_thread();
    let libraries = LibrarySet::default();
    let names = libraries.names();
    assert!(!names.is_empty());
    exercise(|| libraries.try_names(), names, 1);
    let minimal = LibrarySet::only(&[]).unwrap();
    exercise(|| minimal.try_names(), vec!["base"], 1);
    let source = "(define-syntax inc (syntax-rules () ((_ x) (+ x 1)))) (define-syntax twice (syntax-rules () ((_ x) (+ x x))))";
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval(source).unwrap();
    let names = vm.syntax_bindings();
    assert!(names.iter().any(|s| s == "inc"));
    assert!(names.iter().any(|s| s == "twice"));
    let requests = names.len() + 1;
    exercise(|| vm.try_syntax_bindings(), names, requests);
    assert_eq!(vm.eval("(twice (inc 20))").unwrap().values, ["42"]);
    #[cfg(feature = "std")]
    {
        use parrot_scheme_rust::{Engine, EngineConfig};
        let mut engine = Engine::new(EngineConfig::default());
        let session = engine.interaction().unwrap();
        session.evaluate("queries.ss", source).unwrap();
        exercise(|| session.syntax_bindings(), vm.syntax_bindings(), requests);
        assert_eq!(
            session
                .evaluate("after.ss", "(twice (inc 20))")
                .unwrap()
                .values,
            ["42"]
        );
    }
    println!(
        "denials={}",
        2 * (requests * (1 + usize::from(cfg!(feature = "std"))) + 2)
    );
}
