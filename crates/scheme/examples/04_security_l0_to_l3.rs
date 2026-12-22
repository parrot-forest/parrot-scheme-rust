//! Example 04: L0–L3 Security Profiles, Macro-Smuggling Defense & Ceiling Clamp
//!
//! Demonstrates all 5 security modes (`data_only`, `restricted_expr`, `restricted_pure`,
//! `capability_sandbox`, `trusted_host`) and how post-expansion bytecode verification blocks
//! `(rename ...)` and `syntax-rules` smuggling attacks.

use parrot_scheme_rust::{Datum, EngineSecurityPolicy, Limits, Vm, verify_datum_pure};

fn main() {
    // L0 DATA_ONLY: pure datum verification only, evaluation rejected
    let sample = Datum::list(vec![Datum::symbol("ok"), Datum::Boolean(true)]);
    verify_datum_pure(&sample, 64, 1024, 4096).expect("pure datum accepted");
    let mut l0 = Vm::with_policy(Limits::default(), EngineSecurityPolicy::data_only()).unwrap();
    let l0_err = l0.eval("(+ 1 2)").unwrap_err();
    println!("[L0 DATA_ONLY] eval blocked: {}", l0_err.message);

    // L1-EXPR: pure expression allowed; closures & mutation blocked by bytecode verifier
    let mut l1_expr =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_expr()).unwrap();
    let res = l1_expr
        .eval("(import (rnrs base)) (if (> 10 2) (* 6 7) 0)")
        .unwrap();
    println!("[L1-EXPR] pure expr = {:?}", res.values);
    let closure_err = l1_expr
        .eval("(import (rnrs base)) ((lambda (x) x) 1)")
        .unwrap_err();
    println!("[L1-EXPR] closure blocked: {}", closure_err.message);

    // L1-COMPUTE: recursion allowed; macro-smuggled `set!` & non-data closure output blocked
    let mut l1_pure =
        Vm::with_policy(Limits::default(), EngineSecurityPolicy::restricted_pure()).unwrap();
    let smuggle_err = l1_pure
        .eval(
            "(import (rnrs base))
             (define-syntax sneak (syntax-rules () ((_ x v) (set! x v))))
             (let ((a 1)) (sneak a 2) a)",
        )
        .unwrap_err();
    println!("[L1-COMPUTE] macro-smuggled set! blocked: {}", smuggle_err.message);

    let non_data_err = l1_pure
        .eval("(import (rnrs base)) (lambda (x) (+ x 1))")
        .unwrap_err();
    println!("[L1-COMPUTE] closure return blocked: {}", non_data_err.message);

    // Ceiling clamp is fail-closed: requesting above ceiling returns Err; tightening succeeds
    let ceiling = EngineSecurityPolicy::restricted_pure();
    let esc = EngineSecurityPolicy::trusted_host()
        .clamp_within(&ceiling)
        .unwrap_err();
    println!("[Ceiling Clamp] escalation rejected: {}", esc.message);
    let tightened = EngineSecurityPolicy::restricted_expr()
        .clamp_within(&ceiling)
        .expect("downward clamp accepted");
    println!("[Ceiling Clamp] downward clamp ok: {:?}", tightened.mode);
}
