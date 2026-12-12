use super::*;
use crate::{Datum, NativeLibrary};
use alloc::{collections::BTreeMap, sync::Arc, vec};
use core::sync::atomic::{AtomicUsize, Ordering};

fn declaration() -> Declaration {
    Declaration {
        capability: "device.read".into(),
        effect: Effect::Pure,
        thread: ThreadPolicy::Owner,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![],
        cost_units: 1,
        maximum_wait: Duration::ZERO,
    }
}

#[test]
fn effectful_entries_and_capability_names() {
    for effect in [
        Effect::Pure,
        Effect::DeviceRead,
        Effect::UiRead,
        Effect::UiWrite,
        Effect::StorageRead,
        Effect::StorageWrite,
        Effect::Network,
        Effect::Events,
        Effect::Log,
    ] {
        assert_eq!(
            HostFunctionSpec::new(Declaration {
                effect,
                ..declaration()
            })
            .is_ok(),
            effect == Effect::Pure
        );
        assert_eq!(
            HostFunctionSpec::new(Declaration {
                effect,
                thread: ThreadPolicy::OwnerNonMain,
                ..declaration()
            })
            .unwrap()
            .declaration()
            .effect,
            effect
        );
    }
    for bad in [
        "",
        "Device.Read",
        "device..read",
        ".read",
        "device/read",
        &"a".repeat(129),
    ] {
        assert!(
            HostFunctionSpec::new(Declaration {
                capability: bad.into(),
                ..declaration()
            })
            .is_err()
        );
    }
    let spec = HostFunctionSpec::new(Declaration {
        capability: "ui.read-tree".into(),
        ..declaration()
    })
    .unwrap();
    assert_eq!(spec.declaration().capability, "ui.read-tree");
}

#[test]
fn unicode_and_collection_schemas_bound_actual_elements() {
    let mut vm = Vm::default();
    for (kind, limit, value, expected) in [
        (Kind::String, 1, Datum::String("😀".into()), true),
        (Kind::String, 1, Datum::String("😀a".into()), false),
        (Kind::Symbol, 1, Datum::symbol("😀"), true),
        (Kind::Symbol, 1, Datum::symbol("😀a"), false),
        (Kind::Bytevector, 2, Datum::Bytevector(vec![0; 2]), true),
        (Kind::Bytevector, 1, Datum::Bytevector(vec![0; 2]), false),
        (
            Kind::Vector,
            1,
            Datum::Vector(vec![Datum::Boolean(true)]),
            true,
        ),
        (
            Kind::Vector,
            0,
            Datum::Vector(vec![Datum::Boolean(true)]),
            false,
        ),
        (Kind::Boolean, 0, Datum::Boolean(false), true),
        (Kind::Boolean, 0, Datum::Number(Number::integer(0)), false),
    ] {
        let root = vm.import_value(&value, false).unwrap();
        assert_eq!(
            Schema::new(kind, limit)
                .unwrap()
                .accepts(&vm, &root)
                .unwrap(),
            expected
        );
    }
    for (value, bits, expected) in [
        ("9223372036854775808", 64, true),
        ("18446744073709551616", 64, false),
        ("-1", 0, true),
        ("-2", 1, true),
        ("-3", 1, false),
        ("1/2", 64, false),
        ("0.0", 64, false),
    ] {
        let datum = crate::read(value, &crate::Limits::default())
            .unwrap()
            .remove(0);
        let root = vm.import_value(&datum, false).unwrap();
        assert_eq!(
            Schema::new(Kind::ExactInteger, bits)
                .unwrap()
                .accepts(&vm, &root)
                .unwrap(),
            expected
        );
    }
    assert!(Schema::new(Kind::Any, 1_048_577).is_err());
    let token = HostType::<u8>::new("test.reference").unwrap();
    let other = HostType::<u8>::new("test.reference").unwrap();
    let root = vm.import_reference(token.wrap(7).unwrap()).unwrap();
    assert!(Schema::reference(&token).accepts(&vm, &root).unwrap());
    assert!(!Schema::reference(&other).accepts(&vm, &root).unwrap());
    assert!(
        Schema::new(Kind::Any, 0)
            .unwrap()
            .accepts(&Vm::default(), &root)
            .is_err()
    );
}

#[test]
fn immutable_signatures_optional_suffixes_and_result_counts() {
    let boolean = Schema::new(Kind::Boolean, 0).unwrap();
    let mut arguments = vec![boolean.clone(), Schema::new(Kind::String, 8).unwrap()];
    let mut results = vec![boolean];
    let spec = HostFunctionSpec::new(Declaration {
        minimum_arguments: 1,
        arguments: arguments.clone(),
        results: results.clone(),
        ..declaration()
    })
    .unwrap();
    arguments.clear();
    results.clear();
    let mut vm = Vm::default();
    let b = vm.import_value(&Datum::Boolean(true), false).unwrap();
    let f = vm.import_value(&Datum::Boolean(false), false).unwrap();
    let s = vm
        .import_value(&Datum::String("optional".into()), false)
        .unwrap();
    assert!(
        spec.accepts_arguments(&vm, core::slice::from_ref(&b))
            .unwrap()
    );
    assert!(spec.accepts_arguments(&vm, &[f.clone(), s]).unwrap());
    assert!(!spec.accepts_arguments(&vm, &[]).unwrap());
    assert!(
        !spec
            .accepts_arguments(&vm, &[b.clone(), f.clone()])
            .unwrap()
    );
    assert!(
        spec.accepts_results(&vm, core::slice::from_ref(&b))
            .unwrap()
    );
    assert!(!spec.accepts_results(&vm, &[]).unwrap());
    assert!(!spec.accepts_results(&vm, &[b, f]).unwrap());
}

#[test]
fn invalid_signature_budgets_and_waits() {
    assert!(
        HostFunctionSpec::new(Declaration {
            minimum_arguments: 1,
            ..declaration()
        })
        .is_err()
    );
    for cost_units in [0, 1_048_577] {
        assert!(
            HostFunctionSpec::new(Declaration {
                cost_units,
                ..declaration()
            })
            .is_err()
        );
    }
    assert!(
        HostFunctionSpec::new(Declaration {
            maximum_wait: Duration::from_secs(86_400) + Duration::from_nanos(1),
            ..declaration()
        })
        .is_err()
    );
    assert!(
        HostFunctionSpec::new(Declaration {
            maximum_wait: Duration::from_secs(86_400),
            cost_units: 1_048_576,
            ..declaration()
        })
        .is_ok()
    );
}

#[test]
fn scheme_calls_validate_before_admission_and_after_callback() {
    let boolean = Schema::new(Kind::Boolean, 0).unwrap();
    let spec = HostFunctionSpec::new(Declaration {
        minimum_arguments: 1,
        arguments: vec![boolean.clone()],
        results: vec![boolean],
        ..declaration()
    })
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let function = spec
        .synchronous(
            move |_, _| {
                count.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
            |cx, roots| {
                if cx.export(&roots[0])? == Datum::Boolean(true) {
                    Ok(roots.to_vec())
                } else {
                    Ok(vec![])
                }
            },
        )
        .unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "host spec",
            vec![1],
            BTreeMap::from([("checked".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(vm.eval("(import (rnrs) (host spec)) (checked 0)").is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(vm.eval("(import (rnrs) (host spec)) (checked #f)").is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(vm.eval("(import (rnrs) (host spec)) (checked #t)").is_ok());
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}
