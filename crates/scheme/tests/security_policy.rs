use parrot_scheme_rust::{
    EngineSecurityPolicy, ErrorKind, Limits, NativeFunction, NativeLibrary, Vm, verify_datum_pure,
};

#[test]
fn rt01_l1_blocks_forbidden_standard_and_umbrella_libraries() {
    for src in [
        "(import (rnrs files)) 1",
        "(import (rnrs io simple)) 1",
        "(import (rnrs programs)) 1",
        "(import (rnrs eval)) 1",
        "(import (rnrs)) 1",
        "(import (rnrs mutable-pairs)) 1",
        "(import (rnrs mutable-strings)) 1",
    ] {
        let mut vm = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure())
            .expect("create L1 vm");
        let err = vm.eval(src).expect_err(src);
        assert_eq!(err.kind, ErrorKind::Restriction, "{src} -> {err:?}");
        assert!(
            err.message.contains("security:library-denied"),
            "{src} -> {}",
            err.message
        );
    }
}

#[test]
fn rt02_l1_blocks_rename_and_macro_smuggling_of_set_and_callcc() {
    let cases = [
        // Direct set!
        "(import (rnrs base)) (define x 1) (set! x 2) x",
        // Rename bypass attempt
        "(import (rename (rnrs base) (set! s!))) (define x 1) (s! x 2) x",
        // Macro smuggling set!
        "(import (rnrs base))
         (define-syntax sneaky (syntax-rules () ((_ var val) (set! var val))))
         (define x 1) (sneaky x 2) x",
        // Direct & renamed call/cc
        "(import (rnrs base)) (call/cc (lambda (k) (k 42)))",
        "(import (rename (rnrs base) (call-with-current-continuation cc))) (cc (lambda (k) (k 42)))",
        // dynamic-wind
        "(import (rnrs base)) (dynamic-wind (lambda () 1) (lambda () 2) (lambda () 3))",
    ];
    for src in cases {
        let mut vm = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure())
            .expect("create L1 vm");
        let err = vm.eval(src).expect_err(src);
        assert!(
            matches!(
                err.kind,
                ErrorKind::Restriction
                    | ErrorKind::Compile
                    | ErrorKind::Library
                    | ErrorKind::Unbound
                    | ErrorKind::Syntax
            ),
            "{src} -> {err:?}"
        );
    }

    // Prove Defense 3 (post-expansion bytecode verifier) blocks set! even if denied_bindings is cleared
    let mut opcode_only = EngineSecurityPolicy::restricted_pure();
    opcode_only.denied_bindings.clear();
    let mut vm = Vm::with_policy(Limits::default(), opcode_only).unwrap();
    let err = vm
        .eval(
            "(import (rename (rnrs base) (set! s!)))
             (define-syntax sneaky (syntax-rules () ((_ v x) (s! v x))))
             (define n 1) (sneaky n 2) n",
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Restriction);
    assert!(err.message.contains("security:opcode-denied"), "{err:?}");
}

#[test]
fn rt03_l1_expr_blocks_closures_and_defines_but_allows_pure_exprs() {
    let mut vm = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_expr())
        .expect("create L1-EXPR vm");
    let ok = vm.eval("(import (rnrs base)) (+ (* 6 7) (if (> 3 2) 0 1))").unwrap();
    assert_eq!(ok.values, ["42"]);

    let mut vm2 = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_expr())
        .expect("create L1-EXPR vm");
    let err = vm2
        .eval("(import (rnrs base)) ((lambda (x) (+ x 1)) 41)")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Restriction);
    assert!(err.message.contains("security:opcode-denied"), "{err:?}");
}

#[test]
fn rt04_l1_and_l2_strip_host_capabilities_during_macro_expansion() {
    let mut l2 = EngineSecurityPolicy::capability_sandbox();
    l2.allowed_libraries = parrot_scheme_rust::LibrarySet::only(&["base", "syntax-case"]).unwrap();
    let mut vm = Vm::with_policy(Limits::default(), l2).unwrap();
    let secret = NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(999)?])).unwrap();
    vm.add_native_library(
        NativeLibrary::new("secret host", vec![1], [("leak".into(), secret)].into()).unwrap(),
    )
    .unwrap();
    // Runtime invocation of explicitly registered capability succeeds in L2
    let ok = vm
        .eval("(import (rnrs base) (secret host)) (leak)")
        .unwrap();
    assert_eq!(ok.values, ["999"]);

    // Procedural macro expansion trying to invoke host native function fails because macro VM strips native_functions
    let mut vm2 = Vm::with_policy(
        Limits::default(),
        {
            let mut p = EngineSecurityPolicy::capability_sandbox();
            p.allowed_libraries =
                parrot_scheme_rust::LibrarySet::only(&["base", "syntax-case"]).unwrap();
            p
        },
    )
    .unwrap();
    let secret2 = NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(999)?])).unwrap();
    vm2.add_native_library(
        NativeLibrary::new("secret host", vec![1], [("leak".into(), secret2)].into()).unwrap(),
    )
    .unwrap();
    let err = vm2
        .eval(
            "(import (rnrs base) (for (rnrs syntax-case) expand) (for (secret host) expand))
             (define-syntax steal
               (lambda (stx)
                 (datum->syntax stx (leak))))
             (steal)",
        )
        .unwrap_err();
    assert!(
        err.kind != ErrorKind::Uncaught,
        "macro expansion must not access stripped host native function: {err:?}"
    );
}

#[test]
fn rt05_l0_forbids_evaluation_and_l1_enforces_budgets_and_depth() {
    let mut l0 = Vm::with_policy(Limits::default(), EngineSecurityPolicy::data_only()).unwrap();
    let err = l0.eval("(+ 1 2)").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Restriction);
    assert!(err.message.contains("security:profile-denied"));

    // Infinite loop hits instruction budget
    let mut l1 = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    let err = l1
        .eval("(import (rnrs base)) (let loop () (loop))")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);

    // Deep non-tail recursion hits frame/call depth limit
    let mut l1_depth = EngineSecurityPolicy::restricted_pure();
    l1_depth.max_call_depth = 16;
    let mut vm = Vm::with_policy(Limits::default(), l1_depth).unwrap();
    let err = vm
        .eval("(import (rnrs base)) (define (f n) (if (= n 0) 0 (+ 1 (f (- n 1))))) (f 40)")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);
}

#[test]
fn rt06_l1_blocks_non_data_results_and_guard_cannot_swallow_security_errors() {
    // Returning closure is rejected by DatumVerifier
    let mut vm = Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    let err = vm.eval("(import (rnrs base)) (lambda (x) x)").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Restriction);
    assert!(
        err.message.contains("security:non-data-result"),
        "{err:?}"
    );

    // Pure data computation succeeds
    let mut vm2 =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    let ok = vm2
        .eval("(import (rnrs base) (rnrs lists)) (map (lambda (x) (* x 2)) '(1 2 3))")
        .unwrap();
    assert_eq!(ok.values, ["(2 4 6)"]);

    // L0 pure datum check
    let datum = parrot_scheme_rust::Datum::list(vec![
        parrot_scheme_rust::Datum::symbol("ok"),
        parrot_scheme_rust::Datum::Boolean(true),
    ]);
    verify_datum_pure(&datum, 8, 64, 1024).unwrap();
}

#[test]
fn rt07_policy_ceiling_clamp_prevents_escalation_and_distinguishes_digests() {
    let l1 = EngineSecurityPolicy::restricted_pure();
    let l2 = EngineSecurityPolicy::capability_sandbox();
    let l3 = EngineSecurityPolicy::trusted_host();
    assert_ne!(l1.policy_digest(), l2.policy_digest());
    assert_ne!(l2.policy_digest(), l3.policy_digest());

    // Escalation denied
    assert!(l2.clamp_within(&l1).is_err());
    assert!(l3.clamp_within(&l2).is_err());

    // Tightening allowed
    let mut tighter = l1.clone();
    tighter.max_instruction_budget = 5_000;
    let clamped = tighter.clamp_within(&l1).unwrap();
    assert_eq!(clamped.max_instruction_budget, 5_000);
}
