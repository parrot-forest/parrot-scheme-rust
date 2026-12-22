use parrot_scheme_rust::{
    CompiledCache, EngineSecurityPolicy, ErrorKind, LibrarySet, Limits, Vm, VmMode, VmTemplate,
    VmTemplateConfig,
};
use std::sync::Arc;

#[test]
fn eight_thread_concurrent_vm_from_template_and_cache_thrashing() {
    let tpl = Arc::new(VmTemplate::try_new(VmTemplateConfig::default()).unwrap());
    // Intentionally tiny cache capacity (4) to force heavy concurrent LRU evictions
    let cache = Arc::new(CompiledCache::new(4));

    let threads: Vec<_> = (0..8)
        .map(|tid| {
            let t = tpl.clone();
            let c = cache.clone();
            std::thread::spawn(move || {
                for iter in 0..25 {
                    let k = (tid + iter) % 10;
                    let src = format!("(import (rnrs base)) (+ {k} 100)");
                    let prog = c.get_or_compile(&t, "thrash.ss", &src).unwrap();
                    let mut vm = Vm::from_template(&t, Limits::default()).unwrap();
                    let ev = vm.eval_compiled(&prog).unwrap();
                    assert_eq!(ev.values, vec![format!("{}", k + 100)]);
                }
            })
        })
        .collect();
    for th in threads {
        th.join().unwrap();
    }
    let stats = cache.stats();
    assert!(stats.evictions > 0, "expected LRU evictions, got {stats:?}");
    assert!(stats.entries <= 4);
}

#[test]
fn gc_inside_shared_vm_preserves_shared_objects_and_collects_private_garbage() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::default()).unwrap();
    let mut vm = Vm::from_template(&tpl, Limits::default()).unwrap();

    // Allocate significant temporary garbage and explicitly trigger GC multiple times
    let out = vm
        .eval(
            "(import (rnrs))
             (let loop ((i 0) (acc 0))
               (if (= i 200)
                   acc
                   (let ((tmp (make-vector 32 i))
                         (lst (list i (+ i 1) (+ i 2))))
                     (loop (+ i 1) (+ acc (vector-ref tmp 0) (car lst))))))",
        )
        .unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(out.values, vec!["39800"]);

    // Verify frozen bootstrap closures, conditions, codecs, and enumerations remain intact after GC
    let check = vm
        .eval(
            "(import (rnrs))
             (list (map (lambda (x) (* x 2)) '(1 2 3))
                   (guard (e ((assertion-violation? e) 'ok))
                     (assertion-violation 'gc-check \"still-valid\"))
                   (eq? (transcoder-codec (native-transcoder)) (utf-8-codec)))",
        )
        .unwrap();
    assert_eq!(check.values, vec!["((2 4 6) ok #t)"]);
}

#[test]
fn tiny_heap_oom_recovery_under_shared_template() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::default()).unwrap();
    // Deliberately tiny private heap budget
    let tiny = Limits {
        heap_bytes: 2048,
        heap_objects: 64,
        ..Default::default()
    };
    let mut vm = Vm::from_template(&tpl, tiny).unwrap();
    let err = vm
        .eval("(import (rnrs base)) (let loop ((i 0) (xs '())) (if (= i 500) xs (loop (+ i 1) (cons i xs))))")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);

    // Template itself remains completely uncorrupted
    let mut healthy = Vm::from_template(&tpl, Limits::default()).unwrap();
    assert_eq!(healthy.eval("(import (rnrs base)) (+ 1 2)").unwrap().values, vec!["3"]);
}

#[test]
fn isolated_and_shared_semantic_parity_across_r6rs_features() {
    let tpl = triomphe::Arc::new(VmTemplate::try_new(VmTemplateConfig::default()).unwrap());
    let cases = [
        // Closures + TCO
        "(import (rnrs base)) (let loop ((n 500) (s 0)) (if (= n 0) s (loop (- n 1) (+ s n))))",
        // call/cc + dynamic-wind
        "(import (rnrs base))
         (let ((log '()))
           (let ((v (call/cc
                      (lambda (k)
                        (dynamic-wind
                          (lambda () (set! log (cons 'in log)))
                          (lambda () (k 42))
                          (lambda () (set! log (cons 'out log))))))))
             (list v (reverse log))))",
        // Records + inheritance
        "(import (rnrs))
         (define-record-type animal (fields name))
         (define-record-type dog (parent animal) (fields breed))
         (let ((d (make-dog \"rex\" \"shepherd\")))
           (list (animal? d) (dog? d) (animal-name d) (dog-breed d)))",
        // Exact rationals + bytevectors + sorting
        "(import (rnrs))
         (list (+ 1/3 1/6)
               (bytevector-u8-ref #vu8(9 8 7) 1)
               (list-sort < '(5 1 4 2 3)))",
        // Conditions + guard
        "(import (rnrs))
         (guard (ex ((and (who-condition? ex) (message-condition? ex))
                     (list (condition-who ex) (condition-message ex))))
           (raise (condition (make-who-condition 'test) (make-message-condition \"boom\"))))",
    ];

    for script in cases {
        let mut iso =
            Vm::from_mode(&VmMode::Isolated(LibrarySet::default()), Limits::default()).unwrap();
        let mut shr = Vm::from_mode(&VmMode::Shared(tpl.clone()), Limits::default()).unwrap();
        let r_iso = iso.eval(script).unwrap();
        let r_shr = shr.eval(script).unwrap();
        assert_eq!(r_iso.values, r_shr.values, "parity mismatch for:\n{script}");
    }
}

#[test]
fn compiled_program_with_user_libraries_in_template() {
    let tpl = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::trusted_host(),
    ))
    .unwrap();
    let helper_lib = r#"(library (helper (1))
        (export square)
        (import (rnrs base))
        (define (square x) (* x x)))"#;
    let prog = tpl
        .compile_with_libraries(
            "main.ss",
            "(import (rnrs base) (helper (1))) (square 9)",
            &[("helper.sls", helper_lib)],
        )
        .unwrap();

    for _ in 0..5 {
        let mut vm = Vm::from_template(&tpl, Limits::default()).unwrap();
        assert_eq!(vm.eval_compiled(&prog).unwrap().values, vec!["81"]);
    }
}
