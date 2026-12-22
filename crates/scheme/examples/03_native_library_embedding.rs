//! Example 03: Rust Host Embedding + Custom NativeLibrary + Opaque HostType<T> Handles
//!
//! Demonstrates injecting stateful Rust domain capabilities via `NativeLibrary`,
//! exchanging unforgeable `HostType<Account>` handles, and calling Scheme closures from Rust.

use parrot_scheme_rust::{
    Datum, HostType, Limits, NativeFunction, NativeLibrary, Vm, VmTemplate, VmTemplateConfig,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

struct Account {
    owner: String,
    balance: Mutex<i64>,
}

fn main() -> parrot_scheme_rust::Result<()> {
    let account_type: HostType<Arc<Account>> = HostType::new("demo.account")?;
    let t_open = account_type.clone();
    let t_dep = account_type.clone();
    let t_bal = account_type.clone();

    let mut fns = BTreeMap::new();
    fns.insert(
        "account-open".into(),
        NativeFunction::new(2, 2, move |ctx, args| {
            let Datum::String(owner) = ctx.export(&args[0])? else {
                panic!("expected owner string");
            };
            let initial: i64 = ctx.write(&args[1])?.parse().unwrap();
            let acct = Arc::new(Account {
                owner,
                balance: Mutex::new(initial),
            });
            Ok(vec![ctx.import_reference(t_open.wrap(acct)?)?])
        })?,
    );
    fns.insert(
        "account-deposit!".into(),
        NativeFunction::new(2, 2, move |ctx, args| {
            let href = ctx.export_reference(&args[0])?;
            let acct = t_dep.unwrap(&href)?;
            let delta: i64 = ctx.write(&args[1])?.parse().unwrap();
            let mut bal = acct.balance.lock().unwrap();
            *bal += delta;
            Ok(vec![ctx.integer(*bal)?])
        })?,
    );
    fns.insert(
        "account-summary".into(),
        NativeFunction::new(1, 1, move |ctx, args| {
            let href = ctx.export_reference(&args[0])?;
            let acct = t_bal.unwrap(&href)?;
            let bal = *acct.balance.lock().unwrap();
            let text = format!("{}:{bal}", acct.owner);
            Ok(vec![ctx.import(&Datum::String(text))?])
        })?,
    );

    let bank_lib = NativeLibrary::new("demo bank", vec![1], fns)?;
    let mut cfg = VmTemplateConfig::default();
    cfg.native_libraries.push(bank_lib);
    let tpl = VmTemplate::try_new(cfg)?;

    let mut vm = Vm::from_template(&tpl, Limits::default())?;
    let eval = vm.eval(
        r#"(import (rnrs base) (demo bank))
           (let ((a (account-open "alice" 100)))
             (account-deposit! a 25)
             (account-deposit! a 17)
             (account-summary a))"#,
    )?;
    println!("[03_native_library_embedding] result = {:?}", eval.values);
    assert_eq!(eval.values, vec!["\"alice:142\""]);
    Ok(())
}
