//! Example 02: Shared VmTemplate + LRU CompiledCache + Multi-Thread COW Isolation
//!
//! Demonstrates zero-bootstrap startup, zero-copy CompiledProgram execution across 4 OS threads,
//! and Share-Nothing Copy-on-Write isolation when one VM shadows global bindings.

use parrot_scheme_rust::{
    CompiledCache, EngineSecurityPolicy, Limits, Vm, VmTemplate, VmTemplateConfig,
};
use std::sync::Arc;

fn main() -> parrot_scheme_rust::Result<()> {
    let template = Arc::new(VmTemplate::try_new(VmTemplateConfig::default())?);
    let cache = Arc::new(CompiledCache::new(64));

    let script = "(import (rnrs base)) (let loop ((n 20) (a 0) (b 1)) (if (= n 0) a (loop (- n 1) b (+ a b))))";

    // Run concurrently across 4 threads sharing one VmTemplate and CompiledCache
    let handles: Vec<_> = (0..4)
        .map(|tid| {
            let tpl = template.clone();
            let c = cache.clone();
            std::thread::spawn(move || {
                let prog = c.get_or_compile(&tpl, "fib20.ss", script).unwrap();
                let mut vm = Vm::from_template(&tpl, Limits::default()).unwrap();
                let eval = vm.eval_compiled(&prog).unwrap();
                assert_eq!(eval.values, vec!["6765"]);
                println!("[thread-{tid}] fib(20) = {}", eval.values[0]);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }

    // Prove COW isolation: VM A mutates `+`, VM B remains unaffected
    let mut vm_a = Vm::from_template(&template, Limits::default())?;
    let mut vm_b = Vm::from_template(&template, Limits::default())?;
    vm_a.eval("(set! + (lambda (x y) (* x y)))")?;
    assert_eq!(vm_a.eval("(+ 6 7)")?.values, vec!["42"]);
    assert_eq!(vm_b.eval("(+ 6 7)")?.values, vec!["13"]);

    // Prove cache fingerprint isolation across security policies
    let sandbox_tpl = VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::restricted_pure(),
    ))?;
    let _ = cache.get_or_compile(&sandbox_tpl, "fib20.ss", script)?;
    println!("[02_shared_template_cache] cache stats = {:?}", cache.stats());
    Ok(())
}
