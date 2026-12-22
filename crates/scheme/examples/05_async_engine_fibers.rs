//! Example 05: Multi-Fiber `Engine` with Shared `VmTemplate` & Cooperative Slicing
//!
//! Demonstrates running concurrent Scheme fibers inside `EngineConfig::with_template`,
//! advancing them cooperatively via `run_slice`, and cleanly cancelling a runaway fiber.

use parrot_scheme_rust::{
    Engine, EngineConfig, EngineSecurityPolicy, FiberState, VmTemplate, VmTemplateConfig,
};

fn main() -> parrot_scheme_rust::Result<()> {
    let tpl = triomphe::Arc::new(VmTemplate::try_new(VmTemplateConfig::with_policy(
        EngineSecurityPolicy::restricted_pure(),
    ))?);
    let mut engine = Engine::try_new(EngineConfig::with_template(tpl))?;

    let good = engine.start("(import (rnrs base)) (let loop ((i 0) (s 0)) (if (= i 50) s (loop (+ i 1) (+ s i))))")?;
    let runaway = engine.start("(import (rnrs base)) (let loop () (loop))")?;

    // Cooperative slice scheduling: advance both fibers in bounded slices
    let mut slices = 0;
    loop {
        slices += 1;
        if good.state() == FiberState::Ready {
            good.run_slice(256)?;
        }
        if runaway.state() == FiberState::Ready {
            let _ = runaway.run_slice(256);
            if slices >= 3 {
                runaway.cancel();
            }
        }
        if good.is_terminal() && runaway.is_terminal() {
            break;
        }
    }

    let good_eval = good.result()?;
    println!("[05_async_engine_fibers] good fiber = {:?} (slices={slices})", good_eval.values);
    println!("[05_async_engine_fibers] runaway fiber state = {:?}", runaway.state());
    assert_eq!(good_eval.values, vec!["1225"]);
    assert_eq!(runaway.state(), FiberState::Cancelled);
    engine.close()?;
    Ok(())
}
