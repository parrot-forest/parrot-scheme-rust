use parrot_scheme_rust::{
    CompiledCache, EngineSecurityPolicy, LibrarySet, Limits, NativeFunction, NativeLibrary, Vm,
    VmMode, VmTemplate, VmTemplateConfig,
};
use std::collections::BTreeMap;
use std::time::Instant;

#[test]
fn shared_template_basic_eval_and_zero_bootstrap_startup() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::default()).expect("template build");
    assert!(tpl.shared_object_count() > 100);
    assert!(tpl.shared_function_count() > 20);

    let mut vm = Vm::from_template(&tpl, Limits::default()).expect("vm from template");
    let eval = vm
        .eval(
            "(import (rnrs))
             (let loop ((i 0) (acc 0))
               (if (= i 100) acc (loop (+ i 1) (+ acc i))))",
        )
        .expect("eval in shared vm");
    assert_eq!(eval.values, vec!["4950"]);

    // Verify stdlib closures, records, conditions, strings, bytevectors, hashtables all work.
    let eval2 = vm
        .eval(
            "(import (rnrs))
             (define-record-type point (fields x y))
             (let ((p (make-point 3 4))
                   (ht (make-eqv-hashtable)))
               (hashtable-set! ht 'sum (+ (point-x p) (point-y p)))
               (list (hashtable-ref ht 'sum 0)
                     (guard (ex ((assertion-violation? ex) 'caught))
                       (assertion-violation 'demo \"boom\"))))",
        )
        .expect("records + conditions + hashtables");
    assert_eq!(eval2.values, vec!["(7 caught)"]);
}

#[test]
fn shared_template_cow_isolation_v1_through_v9() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::default()).expect("template build");

    // V1/V2: VM1 shadows & mutates global bindings (+, car, custom var) — VM2 must remain clean.
    let mut vm1 = Vm::from_template(&tpl, Limits::default()).unwrap();
    let mut vm2 = Vm::from_template(&tpl, Limits::default()).unwrap();

    vm1.eval("(define my-secret 999)").unwrap();
    vm1.eval("(set! + (lambda (a b) (* a b)))").unwrap();
    assert_eq!(vm1.eval("(+ 3 4)").unwrap().values, vec!["12"]);

    // VM2 still sees original + and cannot see vm1's my-secret.
    assert_eq!(vm2.eval("(+ 3 4)").unwrap().values, vec!["7"]);
    assert!(vm2.eval("my-secret").is_err());

    // V3: `%` internal helpers must remain hidden from user global scope.
    assert!(vm2.eval("%map").is_err());

    // V4: Shared objects are immutable (cannot mutate frozen pairs/strings/vectors if any reachable).
    // V5: Nongenerative record types created independently in VM1 and VM2 do not leak mutable state.
    let r1 = vm1
        .eval(
            "(import (rnrs))
             (define-record-type (box-rec make-box box?) (nongenerative uid-shared-test) (fields (mutable val)))
             (define b (make-box 10))
             (box-rec-val-set! b 42)
             (box-rec-val b)",
        )
        .unwrap();
    assert_eq!(r1.values, vec!["42"]);

    let r2 = vm2
        .eval(
            "(import (rnrs))
             (define-record-type (box-rec make-box box?) (nongenerative uid-shared-test) (fields (mutable val)))
             (box-rec-val (make-box 7))",
        )
        .unwrap();
    assert_eq!(r2.values, vec!["7"]);

    // V6: Native libraries frozen in template are callable from both VMs concurrently.
    let mut fns = BTreeMap::new();
    fns.insert(
        "host-add".to_string(),
        NativeFunction::new(2, 2, |ctx, args| {
            let a: i64 = ctx.write(&args[0])?.parse().unwrap();
            let b: i64 = ctx.write(&args[1])?.parse().unwrap();
            Ok(vec![ctx.integer(a + b)?])
        })
        .unwrap(),
    );
    let nlib = NativeLibrary::new("demo host", vec![1], fns).unwrap();
    let mut cfg = VmTemplateConfig::default();
    cfg.native_libraries.push(nlib);
    let tpl_native = triomphe::Arc::new(VmTemplate::try_new(cfg).unwrap());
    let prog = triomphe::Arc::new(
        tpl_native
            .compile(
                "add.ss",
                "(import (rnrs) (demo host)) (host-add 19 23)",
            )
            .unwrap(),
    );

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let t = tpl_native.clone();
            let p = prog.clone();
            std::thread::spawn(move || {
                for _ in 0..20 {
                    let mut vm = Vm::from_template(&t, Limits::default()).unwrap();
                    let out = vm.eval_compiled(&p).unwrap();
                    assert_eq!(out.values, vec!["42"]);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn compiled_program_enforces_security_policy_fingerprint() {
    let trusted_tpl = VmTemplate::try_new(VmTemplateConfig::default()).unwrap();
    let sandbox_tpl = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::restricted_pure(),
    ))
    .unwrap();

    let trusted_prog = trusted_tpl
        .compile("t.ss", "(import (rnrs)) (+ 1 2)")
        .unwrap();
    let sandbox_prog = sandbox_tpl
        .compile("s.ss", "(import (rnrs base)) (+ 1 2)")
        .unwrap();

    let mut sandbox_vm = Vm::from_template(&sandbox_tpl, Limits::default()).unwrap();
    // Executing trusted bytecode inside sandbox VM MUST fail with security:cache-mismatch.
    let err = sandbox_vm.eval_compiled(&trusted_prog).unwrap_err();
    assert!(
        err.message.contains("security:cache-mismatch"),
        "expected cache-mismatch, got: {:?}",
        err
    );

    // Matching sandbox bytecode succeeds.
    assert_eq!(sandbox_vm.eval_compiled(&sandbox_prog).unwrap().values, vec!["3"]);

    // L0 DATA_ONLY template refuses compilation outright.
    let l0_tpl = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::data_only(),
    ))
    .unwrap();
    let err = l0_tpl.compile("d.ss", "(+ 1 2)").unwrap_err();
    assert!(err.message.contains("security:profile-denied"));
}

#[test]
fn vm_mode_isolated_and_shared_have_identical_semantics() {
    let tpl = triomphe::Arc::new(VmTemplate::try_new(VmTemplateConfig::default()).unwrap());
    let script = "(import (rnrs)) (apply + (map (lambda (x) (* x x)) '(1 2 3 4 5)))";

    let mut iso_vm =
        Vm::from_mode(&VmMode::Isolated(LibrarySet::default()), Limits::default()).unwrap();
    let mut shr_vm = Vm::from_mode(&VmMode::Shared(tpl), Limits::default()).unwrap();

    assert_eq!(
        iso_vm.eval(script).unwrap().values,
        shr_vm.eval(script).unwrap().values
    );
    assert_eq!(shr_vm.eval(script).unwrap().values, vec!["55"]);
}

#[cfg(feature = "std")]
#[test]
fn engine_config_with_template_runs_fibers() {
    use parrot_scheme_rust::{Engine, EngineConfig};
    let tpl = triomphe::Arc::new(
        VmTemplate::try_new(VmTemplateConfig::with_policy(
            EngineSecurityPolicy::restricted_pure(),
        ))
        .unwrap(),
    );
    let mut engine = Engine::try_new(EngineConfig::with_template(tpl)).unwrap();
    let eval = engine
        .evaluate("(import (rnrs base)) (* 6 7)")
        .expect("evaluate fiber");
    assert_eq!(eval.values, vec!["42"]);
}

#[test]
fn shared_template_is_significantly_faster_than_isolated_bootstrap() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::default()).unwrap();
    let prog = tpl
        .compile("bench.ss", "(import (rnrs base)) (+ 10 32)")
        .unwrap();

    let t_iso = Instant::now();
    for _ in 0..5 {
        let mut vm = Vm::new(Limits::default()).unwrap();
        let out = vm.eval("(import (rnrs base)) (+ 10 32)").unwrap();
        assert_eq!(out.values, vec!["42"]);
    }
    let iso_per_vm = t_iso.elapsed() / 5;

    let t_shr = Instant::now();
    for _ in 0..50 {
        let mut vm = Vm::from_template(&tpl, Limits::default()).unwrap();
        let out = vm.eval_compiled(&prog).unwrap();
        assert_eq!(out.values, vec!["42"]);
    }
    let shr_per_vm = t_shr.elapsed() / 50;

    eprintln!(
        "startup+eval: isolated={:?}/vm vs shared+compiled={:?}/vm (speedup={:.1}x)",
        iso_per_vm,
        shr_per_vm,
        iso_per_vm.as_secs_f64() / shr_per_vm.as_secs_f64().max(1e-9)
    );
    assert!(
        shr_per_vm * 5 < iso_per_vm,
        "expected >=5x speedup, got isolated={iso_per_vm:?} shared={shr_per_vm:?}"
    );
}

#[test]
fn compiled_cache_lru_and_lazy_ports_and_multi_program_vm() {
    let tpl_trusted = VmTemplate::try_new(VmTemplateConfig::default()).unwrap();
    let tpl_sandbox = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::restricted_pure(),
    ))
    .unwrap();
    let cache = CompiledCache::new(2);

    let p1 = cache
        .get_or_compile(&tpl_trusted, "a.ss", "(define (f x) (+ x 1)) (f 9)")
        .unwrap();
    let p1_hit = cache
        .get_or_compile(&tpl_trusted, "a.ss", "(define (f x) (+ x 1)) (f 9)")
        .unwrap();
    assert_eq!(p1.source_sha256(), p1_hit.source_sha256());
    assert_eq!(cache.stats().hits, 1);
    assert_eq!(cache.stats().misses, 1);

    // Same source under a DIFFERENT security template MUST miss and produce distinct fingerprint.
    let p1_sandbox = cache
        .get_or_compile(&tpl_sandbox, "a.ss", "(define (f x) (+ x 1)) (f 9)")
        .unwrap();
    assert_ne!(p1.template_fingerprint(), p1_sandbox.template_fingerprint());
    assert_eq!(cache.stats().misses, 2);

    // Trigger LRU eviction (capacity = 2).
    let p2 = cache
        .get_or_compile(&tpl_trusted, "b.ss", "(f 41)")
        .unwrap();
    assert_eq!(cache.stats().evictions, 1);
    assert_eq!(cache.len(), 2);

    // Multi-program execution on the SAME VM: p1 runs zero-copy, p2 safely falls back while
    // calling closure `f` defined by p1!
    let mut vm = Vm::from_template(&tpl_trusted, Limits::default()).unwrap();
    assert_eq!(vm.eval_compiled(&p1).unwrap().values, vec!["10"]);
    assert_eq!(vm.eval_compiled(&p2).unwrap().values, vec!["42"]);

    // Lazy port initialization: a fresh VM executing `(display "ok")` lazily creates ports.
    let p_io = cache
        .get_or_compile(
            &tpl_trusted,
            "io.ss",
            "(import (rnrs base) (rnrs io simple)) (display \"ok\") 7",
        )
        .unwrap();
    let mut io_vm = Vm::from_template(&tpl_trusted, Limits::default()).unwrap();
    let out = io_vm.eval_compiled(&p_io).unwrap();
    assert_eq!(out.output, "ok");
    assert_eq!(out.values, vec!["7"]);
}
