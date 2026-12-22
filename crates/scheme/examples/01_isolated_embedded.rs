//! Example 01: Isolated / Embedded Mode (`VmMode::Isolated` + `LibrarySet::only`)
//!
//! Demonstrates minimal-footprint isolated VMs suitable for MCU / embedded targets
//! (`no_std + alloc`, zero global template state, strict heap & instruction budgets).

use parrot_scheme_rust::{LibrarySet, Limits, Vm, VmMode};

fn main() -> parrot_scheme_rust::Result<()> {
    let minimal_libs = LibrarySet::only(&["control"])?;
    let limits = Limits {
        heap_bytes: 512 * 1024,
        heap_objects: 8_192,
        instructions: 100_000,
        source_bytes: 16 * 1024,
        ..Default::default()
    };

    let mut vm = Vm::from_mode(&VmMode::Isolated(minimal_libs), limits)?;
    let out = vm.eval(
        "(import (rnrs base) (rnrs control))
         (let ((acc 0))
           (do ((i 1 (+ i 1)))
               ((> i 10) acc)
             (set! acc (+ acc (* i i)))))",
    )?;
    println!("[01_isolated_embedded] sum(1^2..10^2) = {:?}", out.values);
    assert_eq!(out.values, vec!["385"]);
    Ok(())
}
