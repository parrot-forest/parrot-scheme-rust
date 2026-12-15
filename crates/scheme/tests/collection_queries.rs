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
    vm.start("(f #t)").unwrap();
    verify_event_denials(&vm, "opcode");
    for _ in 0..128 {
        if vm.debug_event().operation == "CALL f" {
            break;
        }
        assert!(matches!(
            vm.run_slice(1).unwrap(),
            parrot_scheme_rust::RunState::Yielded
        ));
    }
    assert_eq!(vm.debug_event().operation, "CALL f");
    verify_event_denials(&vm, "call");
    let parrot_scheme_rust::RunState::Complete(output) = vm.run_slice(1024).unwrap() else {
        panic!("closure did not finish")
    };
    assert_eq!(output.values, ["#t"]);
    verify_snapshot_text();
    verify_debug_bindings();
    verify_snapshot_copy();
    verify_full_snapshot();
}

use parrot_scheme_rust::{DebugSnapshot, RunState};

fn capture(vm: &Vm, deny: usize, persistent: bool) -> DebugSnapshot {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(deny, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.debug_snapshot(None);
    ACTIVE.store(false, Ordering::Relaxed);
    result
}

fn verify_full_snapshot() {
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.eval("(define numbers (vector -42 3/7 2.5 1+2i)) (define shared (list 1 2)) (define alias (vector shared shared)) (define (inner local) (+ 40 (car (cdr local))))").unwrap();
    vm.start("(+ 0 (inner shared))").unwrap();
    for _ in 0..4096 {
        let snap = vm.debug_snapshot(None);
        if snap.frames.len() >= 2
            && snap.frames[0]
                .environments
                .iter()
                .any(|e| e.contains_key("local"))
            && !snap.frames[0].operands.is_empty()
        {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    let baseline = capture(&vm, 0, false);
    let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
    println!(
        "requests={requests} frames={} globals={} truncated={}",
        baseline.frames.len(),
        baseline.globals.len(),
        baseline.truncated
    );
    assert!(!baseline.truncated);
    let numbers = &baseline.globals["numbers"];
    assert!(
        numbers.contains("3/7") && numbers.contains("2.5"),
        "{numbers}"
    );
    assert!(baseline.frames.len() >= 2);
    assert!(
        baseline.frames[0]
            .environments
            .iter()
            .any(|e| e.contains_key("local"))
    );
    assert!(!baseline.frames[0].operands.is_empty());
    assert!(baseline.globals.contains_key("alias") && baseline.globals.contains_key("shared"));
    let expected = format!("{baseline:?}");
    let initial = vm.statistics().instructions;
    assert!(requests > 50);
    for persistent in [false, true] {
        for deny in 1..=requests {
            let partial = capture(&vm, deny, persistent);
            assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0, "{deny}");
            assert!(partial.truncated, "snapshot omitted truncation at {deny}");
            assert_eq!(vm.statistics().instructions, initial);
            assert_eq!(partial.event.source, baseline.event.source);
            assert!(partial.frames.len() <= baseline.frames.len());
            for (name, v) in &partial.globals {
                assert_eq!(baseline.globals.get(name), Some(v));
            }
            assert_eq!(
                format!("{:?}", vm.debug_snapshot(None)),
                expected,
                "retry {deny}"
            );
        }
    }
    let mut completed = false;
    for _ in 0..4096 {
        if let RunState::Complete(result) = vm.run_slice(256).unwrap() {
            assert_eq!(result.values, ["42"]);
            completed = true;
            break;
        }
    }
    assert!(completed);
    assert_eq!(
        vm.eval("(eq? (vector-ref alias 0) (vector-ref alias 1))")
            .unwrap()
            .values,
        ["#t"]
    );
    println!(
        "capture_denials={} retry={} continuation=42 alias=true",
        2 * requests,
        2 * requests
    );
}

fn verify_snapshot_copy() {
    let mut vm = Vm::default();
    vm.start("(+ 11 31)").unwrap();
    let mut saved = vm.debug_snapshot(None);
    assert!(!saved.frames.is_empty());
    saved.globals.clear();
    for i in 0..40 {
        saved
            .globals
            .try_insert(format!("n{i:02}"), format!("v{i}"))
            .unwrap();
    }
    saved.frames[0].environments.push(saved.globals.clone());
    saved.frames[0].operands.push("[#t]".into());
    saved.arguments.push("11".into());
    saved.failure = "测试错误".into();
    let expected = format!("{saved:?}");
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    PERSISTENT.store(false, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let copy = saved.try_clone();
    ACTIVE.store(false, Ordering::Relaxed);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(count > 160);
    assert_eq!(format!("{:?}", copy.unwrap()), expected);
    for persistent in [false, true] {
        for i in 1..=count {
            PERSISTENT.store(persistent, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(i, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let copy = saved.try_clone();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(copy.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(format!("{saved:?}"), expected);
            assert_eq!(format!("{:?}", saved.try_clone().unwrap()), expected);
        }
    }
    println!("copy_denials={}", 2 * count);
}

fn verify_debug_bindings() {
    use parrot_scheme_rust::DebugBindings;
    let mut bindings = DebugBindings::new();
    for n in 0..32 {
        bindings
            .try_insert(format!("k{n:02}"), format!("v{n}"))
            .unwrap();
    }
    assert_eq!(
        bindings
            .try_insert("k03".into(), "replacement".into())
            .unwrap()
            .as_deref(),
        Some("v3")
    );
    assert_eq!(bindings.len(), 32);
    assert_eq!(bindings["k03"], "replacement");
    let expected = bindings.clone();
    for persistent in [false, true] {
        let key = "k03a".to_owned();
        let value = "added".to_owned();
        PERSISTENT.store(persistent, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = bindings.try_insert(key, value);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert_eq!(bindings, expected);
    }
    bindings.try_insert("k03a".into(), "added".into()).unwrap();
    assert_eq!(bindings.keys().nth(4).unwrap(), "k03a");
    assert_eq!(bindings.values().nth(4).unwrap(), "added");
    let owned: Vec<_> = bindings.clone().into_iter().collect();
    assert_eq!(owned.len(), 33);
    assert!(owned.windows(2).all(|pair| pair[0].0 < pair[1].0));
    for (name, value) in &bindings {
        assert_eq!(bindings.get(name), Some(value));
    }
    println!("binding_denials=2");
}

fn verify_snapshot_text() {
    let vm = Vm::default();
    let error = parrot_scheme_rust::Error::new(ErrorKind::Range, "test-range");
    for failure in [None, Some(&error)] {
        let original = vm.debug_snapshot_header(failure);
        assert!(!original.truncated);
        assert_eq!(original.pending, "none");
        assert_eq!(original.state, "SUCCEEDED");
        if let Some(error) = failure {
            assert_eq!(original.event.operation, "ERROR");
            assert_eq!(original.failure, error.to_string());
        }
        // 只测头部，完整快照另含标准库绑定。
        assert!(original.frames.is_empty() && original.globals.is_empty());
        let mut full = vm.debug_snapshot(failure);
        assert!(!full.globals.is_empty());
        full.globals.clear();
        assert_eq!(format!("{full:?}"), format!("{original:?}"));
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PERSISTENT.store(false, Ordering::Relaxed);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let base = vm.debug_snapshot_header(failure);
        ACTIVE.store(false, Ordering::Relaxed);
        let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(count > 4);
        let expected = format!("{original:?}");
        assert_eq!(format!("{base:?}"), expected);
        for persistent in [false, true] {
            for deny in 1..=count {
                PERSISTENT.store(persistent, Ordering::Relaxed);
                FAILED_BYTES.store(0, Ordering::Relaxed);
                PRINT_ALLOCATION.store(0, Ordering::Relaxed);
                DENY_PRINT_ALLOCATION.store(deny, Ordering::Relaxed);
                ACTIVE.store(true, Ordering::Relaxed);
                let partial = vm.debug_snapshot_header(failure);
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
                assert!(partial.truncated, "denial {deny} of {count}");
                assert_eq!(partial.event.source, original.event.source);
                assert_eq!(format!("{:?}", vm.debug_snapshot_header(failure)), expected);
            }
        }
        let label = if failure.is_some() {
            "failure"
        } else {
            "normal"
        };
        println!("{label}_denials={}", count * 2);
    }
}

fn verify_event_denials(vm: &Vm, name: &str) {
    let read = || {
        vm.try_debug_event().map(|event| {
            (
                event.source,
                event.pc,
                event.depth,
                event.instructions,
                event.tail_call,
                event.operation,
                event.procedure,
            )
        })
    };
    verify_all_allocations(name, read);
    let before = read().unwrap();
    for persistent in [false, true] {
        PERSISTENT.store(persistent, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let event = vm.debug_event();
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(event.operation.is_empty() && event.procedure.is_empty());
        assert_eq!(event.source, before.0);
        assert_eq!(
            (event.pc, event.depth, event.instructions, event.tail_call),
            (before.1, before.2, before.3, before.4)
        );
        assert_eq!(read().unwrap(), before);
    }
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
