use parrot_scheme_rust::{
    Datum, DatumReader, EngineSecurityPolicy, ErrorKind, Limits, NativeFunction, NativeLibrary,
    Vm, VmTemplate, VmTemplateConfig, verify_datum_pure,
};
use std::collections::BTreeMap;

#[test]
fn rt06_cyclic_datum_and_deep_ast_nesting_rejected() {
    // Cyclic datum `#0=(1 . #0#)` must fail cleanly in reader (zero eval)
    let mut reader = DatumReader::new("cyclic.sexp", "#0=(1 . #0#)", Limits::default()).unwrap();
    assert!(reader.read_all().is_err(), "cyclic datum must be rejected");

    // Nesting beyond max_ast_depth (64) must fail cleanly
    let deep = format!("{}{}", "(".repeat(80), ")".repeat(80));
    let mut l1 = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    assert!(l1.eval(&deep).is_err(), "deeply nested source must be rejected");

    // verify_datum_pure enforces depth, node, and byte limits
    let mut nested = Datum::Boolean(true);
    for _ in 0..70 {
        nested = Datum::list(vec![nested]);
    }
    assert!(verify_datum_pure(&nested, 64, 10_000, 100_000).is_err());
    assert!(verify_datum_pure(&Datum::String("x".repeat(200)), 64, 100, 100).is_err());
}

#[test]
fn l1_blocks_top_level_and_container_mutation() {
    let mut l1_expr =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_expr()).unwrap();
    for bad in [
        "(import (rnrs base)) (define x 1) (set! x 2)",
        "(import (rnrs base)) (let ((v (vector 1 2))) (vector-set! v 0 9) v)",
        "(import (rnrs base)) (let ((s (string-copy \"ab\"))) (string-set! s 0 #\\z) s)",
        "(import (rnrs base) (rnrs bytevectors)) (let ((b (make-bytevector 2 0))) (bytevector-u8-set! b 0 7) b)",
    ] {
        let err = l1_expr.eval(bad).unwrap_err();
        assert!(
            err.message.contains("security:") || err.kind == ErrorKind::Compile,
            "expected security/compile denial for `{bad}`, got: {err:?}"
        );
    }
}

#[test]
fn l1_blocks_eval_environment_and_dynamic_wind_smuggling() {
    let mut l1 =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    for bad in [
        "(import (rnrs eval)) (eval '(+ 1 2) (environment '(rnrs base)))",
        "(import (rnrs base)) (dynamic-wind (lambda () 1) (lambda () 2) (lambda () 3))",
        "(import (rnrs base)) (define-syntax dw (syntax-rules () ((_ a b c) (dynamic-wind a b c)))) (dw (lambda () 1) (lambda () 2) (lambda () 3))",
        "(import (rnrs base)) (call/cc (lambda (k) (k 1)))",
    ] {
        let err = l1.eval(bad).unwrap_err();
        assert!(
            err.message.contains("security:") || err.kind == ErrorKind::Compile,
            "expected denial for `{bad}`, got: {err:?}"
        );
    }
}

#[test]
fn l1_blocks_non_data_results_and_guard_cannot_swallow_security_errors() {
    let mut l1 =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();

    // Closure return rejected
    let err = l1.eval("(import (rnrs base)) (lambda (x) x)").unwrap_err();
    assert!(err.message.contains("security:non-data-result"));

    // Closure hidden inside a list rejected
    let err2 = l1
        .eval("(import (rnrs base)) (list 1 (lambda (x) x) 3)")
        .unwrap_err();
    assert!(err2.message.contains("security:non-data-result"));

    // Nested guards cannot catch security errors
    let mut l1_cap = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    let err3 = l1_cap
        .eval("(import (rnrs base)) (guard (e1 (#t 'swallowed1)) (guard (e2 (#t 'swallowed2)) (call-with-current-continuation (lambda (k) (k 1)))))")
        .unwrap_err();
    assert!(
        err3.message.contains("security:") || err3.kind == ErrorKind::Compile,
        "guard must never swallow security error: {err3:?}"
    );
}

#[test]
fn l1_runaway_loop_and_memory_bomb_do_not_poison_shared_template() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::restricted_pure(),
    ))
    .unwrap();

    // Runaway infinite loop hits instruction budget
    let mut vm1 = Vm::from_template(
        &tpl,
        Limits {
            instructions: 5_000,
            ..Default::default()
        },
    )
    .unwrap();
    let err = vm1
        .eval("(import (rnrs base)) (let loop ((n 0)) (loop (+ n 1)))")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);

    // Memory bomb hits heap limit
    let mut vm2 = Vm::from_template(
        &tpl,
        Limits {
            heap_bytes: 128 * 1024,
            heap_objects: 2_000,
            ..Default::default()
        },
    )
    .unwrap();
    let bomb_err = vm2
        .eval("(import (rnrs base)) (let loop ((xs '())) (loop (cons 1 xs)))")
        .unwrap_err();
    assert_eq!(bomb_err.kind, ErrorKind::Resource);

    // Sibling VM on the same template runs cleanly
    let mut vm3 = Vm::from_template(&tpl, Limits::default()).unwrap();
    assert_eq!(vm3.eval("(import (rnrs base)) (+ 20 22)").unwrap().values, vec!["42"]);
}

#[test]
fn l2_capability_sandbox_allows_runtime_native_but_blocks_macro_time_native() {
    let mut fns = BTreeMap::new();
    fns.insert(
        "secret-op".into(),
        NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(777)?])).unwrap(),
    );
    let lib = NativeLibrary::new("cap secret", vec![1], fns).unwrap();

    let mut cfg = VmTemplateConfig::with_policy(EngineSecurityPolicy::capability_sandbox());
    cfg.native_libraries.push(lib);
    let tpl = VmTemplate::try_new(cfg).unwrap();

    // Runtime call in L2 works
    let mut vm = Vm::from_template(&tpl, Limits::default()).unwrap();
    let out = vm
        .eval("(import (rnrs base) (cap secret)) (secret-op)")
        .unwrap();
    assert_eq!(out.values, vec!["777"]);

    // Macro-time procedural call attempting to touch host capability fails
    let mut vm_macro = Vm::from_template(&tpl, Limits::default()).unwrap();
    let macro_err = vm_macro
        .eval(
            "(import (rnrs base) (rnrs syntax-case))
             (define-syntax leak
               (lambda (stx)
                 (open-file-input-port \"Cargo.toml\")
                 stx))
             (leak)",
        )
        .unwrap_err();
    assert!(
        macro_err.kind == ErrorKind::Compile
            || macro_err.kind == ErrorKind::Restriction
            || macro_err.kind == ErrorKind::Unbound,
        "unexpected macro error: {macro_err:?}"
    );
}
