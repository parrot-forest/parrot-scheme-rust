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
    vm.eval("(define x (list #t #f)) (define state (vector x x))")
        .unwrap();
    let expected = vm.inspect("state", 0).unwrap();
    assert!(expected.starts_with("value: #1 Vec length=2\n  [0]: #2 Pair\n"));
    assert!(expected.ends_with("  [1]: #ref 2\n"));
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let baseline = vm.inspect("state", 0);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(baseline.unwrap(), expected);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(count > 1);
    exercise(|| vm.inspect("state", 0), expected, count);
    println!("inspection_denials={}", count * 2);
    assert_eq!(
        vm.eval("(eq? (vector-ref state 0) (vector-ref state 1))")
            .unwrap()
            .values,
        ["#t"]
    );
    vm.eval_named("inspect.ss", "(define f (let ((z #t) (a #f)) (lambda (ß . tail) (if ß z a)))) (define multi (case-lambda (() #t) ((b) b)))").unwrap();
    let closure = "closure f parameters=[ß] rest=tail\ncaptured-scope=0\n  a = #f\n  z = #t\n";
    let multi =
        "case-lambda\nclosure  parameters=[] rest=null\nclosure  parameters=[b] rest=null\n";
    let code = [
        "procedure=f parameters=[ß]",
        "0000 inspect.ss:1:55 LOAD(\"\\0GENERATED/6\")",
        "0001 inspect.ss:1:51 JUMPFALSE(4)",
        "0002 inspect.ss:1:57 LOAD(\"\\0GENERATED/4\")",
        "0003 inspect.ss:1:51 JUMP(5)",
        "0004 inspect.ss:1:59 LOAD(\"\\0GENERATED/3\")",
        "0005 inspect.ss:1:32 RETURN",
    ];
    assert_eq!(vm.inspect("f", 0).unwrap(), closure);
    assert_eq!(vm.inspect("multi", 0).unwrap(), multi);
    assert_eq!(vm.disassemble("f").unwrap(), code);
    for name in ["f", "multi"] {
        verify_all_allocations(name, || vm.inspect(name, 0));
    }
    verify_all_allocations("code", || vm.disassemble("f"));
    assert_eq!(
        vm.eval("(list (f #t) (f #f) (multi) (multi #f))")
            .unwrap()
            .values,
        ["(#t #f #t #f)"]
    );
}

fn verify_all_allocations<T: std::fmt::Debug + Eq>(
    name: &str,
    query: impl Fn() -> parrot_scheme_rust::Result<T>,
) {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let baseline = query();
    ACTIVE.store(false, Ordering::Relaxed);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(count > 0);
    exercise(query, baseline.unwrap(), count);
    println!("{name}_denials={}", 2 * count);
}
