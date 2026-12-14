// 放进独立候选的 crates/scheme/tests 下。复用工作区真实分配器及注入规则。
include!("operand_stack_allocation.rs");

#[test]
fn startup_sweep() {
    use parrot_scheme_rust::LibrarySet;
    let number = |name: &str| std::env::var(name).unwrap().parse::<usize>().unwrap();
    let full = number("SWEEP_FULL") != 0;
    let requested = std::env::var("SWEEP_LIBRARIES").unwrap_or_default();
    let names: Vec<_> = requested.split_terminator('\n').collect();
    let libs = if full {
        assert!(names.is_empty());
        LibrarySet::default()
    } else {
        LibrarySet::only(&names).unwrap()
    };
    assert!(names.iter().all(|name| libs.contains(name)));
    let measure = |at, persistent| {
        ACTIVE.set(Some(Injection {
            at,
            persistent,
            ..Injection::default()
        }));
        let result = Vm::with_libraries(Default::default(), libs.clone());
        (result, ACTIVE.replace(None).unwrap())
    };
    let (initial, trace) = measure(0, false);
    drop(initial.unwrap());
    let total = trace.requests;
    eprintln!("total={total}");
    assert!(total > 0);
    let start = number("SWEEP_START");
    let end = number("SWEEP_END");
    if start == 0 && end == 0 {
        return;
    }
    assert!((1..=total).contains(&start) && (start..=total).contains(&end));
    for at in start..=end {
        for persistent in [false, true] {
            eprintln!("at={at} persistent={persistent}");
            let (outcome, trace) = measure(at, persistent);
            assert!(trace.denied > 0);
            if persistent {
                assert_eq!(trace.requests - trace.denied + 1, at);
            } else {
                assert_eq!(trace.denied, 1);
            }
            let err = outcome.err().expect("denied startup allocation");
            assert_eq!(err.kind, ErrorKind::Resource, "allocation {at}");
        }
    }
    let (vm, traced) = measure(0, false);
    let mut recovered = vm.unwrap();
    assert_eq!(total, traced.requests);
    assert_eq!(
        recovered.eval("(let ((n 21)) (+ n n))").unwrap().values,
        ["42"]
    );
    eprintln!("verified={start}..={end}");
}
