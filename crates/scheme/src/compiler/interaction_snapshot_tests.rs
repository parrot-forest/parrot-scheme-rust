use super::*;
use crate::ResourceLimits;
use crate::resources::ResourceBudget;

fn compile_again(realm: &Realm, bytes: u64, work: u64, source: &str) -> Result<Program> {
    let mut expansion = Expansion::default();
    expansion.locations =
        crate::DatumReader::new("next.ss", source, Limits::default())?.read_all()?;
    expansion.attach_budget(Some(ResourceBudget::new(ResourceLimits {
        allocation_bytes: bytes,
        source_bytes: 0,
        snapshot_bytes: 0,
        work_units: work,
    })?));
    compile_interaction(&Limits::default(), realm.clone(), &[], &[], &mut expansion)
}

fn rejects_then_recovers(bindings: InteractionBindings, bytes: u64, work: u64) {
    let realm = Realm {
        interaction: Some(bindings.into()),
        ..Realm::default()
    };
    let source = if realm.interaction.as_ref().unwrap().imports.is_empty() {
        "0"
    } else {
        let retained = &realm.interaction.as_ref().unwrap().imports;
        let read_only = compile_again(&realm, bytes, work, "0").expect("read-only submission");
        assert!(triomphe::Arc::ptr_eq(
            &read_only.realm.interaction.as_ref().unwrap().imports,
            retained
        ));
        "(import (only (rnrs) +)) 0"
    };
    let error = compile_again(&realm, bytes, work, source)
        .err()
        .expect("snapshot exceeded its allowance");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(compile_again(&realm, 4 << 20, 4 << 20, source).is_ok());
}

#[test]
fn interaction_snapshot_import_canonical_bytes() {
    let mut session = InteractionBindings::default();
    triomphe::Arc::make_mut(&mut session.imports)
        .try_insert(
            "name".into(),
            crate::libraries::Binding {
                canonical: "x".repeat(65536),
                syntax: false,
                phases: Default::default(),
            },
        )
        .unwrap();
    rejects_then_recovers(session, 32768, 1_000_000);
}

#[test]
fn interaction_snapshot_global_bytes() {
    let mut session = InteractionBindings::default();
    session
        .globals
        .set(&"g".repeat(65536), (), &crate::Cancellation::default())
        .unwrap();
    rejects_then_recovers(session, 32768, 1_000_000);
}

#[test]
fn interaction_snapshot_syntax_binding_bytes() {
    let mut session = InteractionBindings::default();
    session
        .syntax
        .bindings
        .set(&"m".repeat(65536), 0, &crate::Cancellation::default())
        .unwrap();
    rejects_then_recovers(session, 32768, 1_000_000);
}

#[test]
fn interaction_snapshot_record_descriptor_bytes() {
    let mut session = InteractionBindings::default();
    session
        .records
        .set("r", &"d".repeat(65536), "", &crate::Cancellation::default())
        .unwrap();
    rejects_then_recovers(session, 32768, 1_000_000);
}

fn exported_record_realm(import: bool) -> Realm {
    let mut session = InteractionBindings::default();
    if import {
        triomphe::Arc::make_mut(&mut session.imports)
            .try_insert(
                "alias".into(),
                crate::libraries::Binding {
                    canonical: "record-key".into(),
                    syntax: true,
                    phases: Default::default(),
                },
            )
            .unwrap();
    }
    let mut records = RecordBindings::default();
    records
        .insert_owned("record-key".into(), ("d".repeat(65536), "c".repeat(65536)))
        .unwrap();
    Realm {
        records: records.into(),
        interaction: Some(session.into()),
        ..Realm::default()
    }
}

#[test]
fn exported_record_table_shares_unreferenced_descriptors_on_read() {
    let realm = exported_record_realm(false);
    let next = compile_again(&realm, 32768, 32768, "0").unwrap();
    assert_eq!(
        realm.records["record-key"].0.as_ptr(),
        next.realm.records["record-key"].0.as_ptr()
    );
}

#[test]
fn exported_record_import_checks_descriptor_bytes_and_work_before_copy() {
    let realm = exported_record_realm(true);
    for (bytes, work) in [(32768, 1_000_000), (1_000_000, 32768)] {
        assert!(matches!(
            compile_again(&realm, bytes, work, "0"),
            Err(Error {
                kind: ErrorKind::Resource,
                ..
            })
        ));
    }
    assert!(compile_again(&realm, 4 << 20, 4 << 20, "0").is_ok());
}

#[test]
fn exported_record_first_write_preserves_old_table_after_resource_error() {
    let old = exported_record_realm(false);
    let mut next = old.clone();
    let mut expansion = Expansion::default();
    expansion.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 32768,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 1_000_000,
        })
        .unwrap(),
    ));
    let new = ("rtd".into(), "rcd".into());
    let error = next.export_record("new", &new, &expansion).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(Arc::ptr_eq(&old.records, &next.records));
    next.export_record("new", &new, &Expansion::default())
        .unwrap();
    assert!(old.records.get("new").is_none());
    assert_eq!(next.records.get("new"), Some(&new));
    assert_eq!(
        next.records.get("record-key"),
        old.records.get("record-key")
    );
}

#[test]
fn exported_record_reexport_checks_comparison_work_without_copying() {
    let old = exported_record_realm(false);
    let mut next = old.clone();
    let record = &old.records["record-key"];
    let mut expansion = Expansion::default();
    expansion.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 32768,
        })
        .unwrap(),
    ));
    assert!(matches!(
        next.export_record("record-key", record, &expansion),
        Err(Error {
            kind: ErrorKind::Resource,
            ..
        })
    ));
    assert!(Arc::ptr_eq(&old.records, &next.records));
    expansion.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 1_000_000,
        })
        .unwrap(),
    ));
    next.export_record("record-key", record, &expansion)
        .unwrap();
    assert!(Arc::ptr_eq(&old.records, &next.records));
}

#[test]
fn interaction_snapshot_phase_magnitude_work() {
    let mut session = InteractionBindings::default();
    triomphe::Arc::make_mut(&mut session.imports)
        .try_insert(
            "phase".into(),
            crate::libraries::Binding {
                canonical: "p".into(),
                syntax: false,
                phases: crate::libraries::Phases::from_levels(vec![
                    num_bigint::BigInt::from(1) << 262144usize,
                ])
                .unwrap(),
            },
        )
        .unwrap();
    rejects_then_recovers(session, 1_000_000, 8192);
}

#[test]
fn interaction_snapshot_rejected_submission_preserves_last_definition() {
    let mut vm = crate::Vm::default();
    vm.enable_interaction().unwrap();
    let name = "name".repeat(8192);
    vm.eval_named("seed.ss", &alloc::format!("(define {name} 41)"))
        .unwrap();
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: 16000,
            source_bytes: 500,
            snapshot_bytes: 0,
            work_units: 1_000_000,
        })
        .unwrap(),
    ));
    let rejected = vm.eval_named("next.ss", "0").unwrap_err();
    assert_eq!(rejected.kind, ErrorKind::Resource);
    vm.attach_budget(None);
    assert_eq!(vm.eval_named("recover.ss", &name).unwrap().values, ["41"]);
}

#[test]
fn readonly_realm_snapshot_retains_exported_name_storage() {
    let source = "(library (demo) (export x) (import (rnrs)) (define x 42)) (import (demo)) x";
    let realm = compile_again(&Realm::default(), 4 << 20, 4 << 20, source)
        .unwrap()
        .realm;
    let next = compile_again(&realm, 4 << 20, 4 << 20, "x").unwrap().realm;
    let names = realm.frozen.as_ref().expect("exported runtime name");
    assert!(!names.is_empty());
    assert!(triomphe::Arc::ptr_eq(names, next.frozen.as_ref().unwrap()));
}

#[test]
fn readonly_realm_snapshot_retains_lexical_binding_storage() {
    let realm = compile_again(
        &Realm::default(),
        4 << 20,
        4 << 20,
        "(lambda (argument) argument)",
    )
    .unwrap()
    .realm;
    let next = compile_again(&realm, 4 << 20, 4 << 20, "42").unwrap().realm;
    let (index, binding) = realm
        .binding_regions
        .iter()
        .enumerate()
        .find_map(|(i, r)| r.get("argument").map(|b| (i, b)))
        .expect("lambda region");
    assert!(core::ptr::eq(
        binding,
        next.binding_regions[index].get("argument").unwrap()
    ));
}

const MACRO_SUBMISSION: &str = "(define-syntax after (syntax-rules () ((_) 42))) (after)";

fn populated_macro_realm() -> Realm {
    let seed = compile_again(
        &Realm::default(),
        4 << 20,
        4 << 20,
        "(define-syntax before (syntax-rules () ((_) 41)))",
    )
    .unwrap()
    .realm;
    // Keep a real binding in slot zero and isolate table costs from binding-map costs.
    let mut slots = seed.macros.to_vec();
    slots.resize(65536, None);
    Realm {
        macros: MacroSlots(Some(triomphe::Arc::new(slots))),
        ..seed
    }
}

#[test]
fn macro_slot_readonly_submission_shares_storage() {
    let old = populated_macro_realm();
    let next = compile_again(&old, 32768, 32768, "(before)").unwrap().realm;
    assert_eq!(old.macros.as_ptr(), next.macros.as_ptr());
}

fn reject_macro_slot_copy(bytes: u64, work: u64) {
    let old = populated_macro_realm();
    let error = compile_again(&old, bytes, work, MACRO_SUBMISSION)
        .err()
        .expect("first write must charge for the retained macro slots");
    assert_eq!(error.kind, ErrorKind::Resource);
    let next = compile_again(&old, 4 << 20, 4 << 20, MACRO_SUBMISSION)
        .unwrap()
        .realm;
    assert_eq!(old.macros.len(), 65536);
    assert_eq!(next.macros.len(), 65537);
    assert!(triomphe::Arc::ptr_eq(
        old.macros[0].as_ref().unwrap(),
        next.macros[0].as_ref().unwrap()
    ));
    assert!(compile_again(&old, 32768, 32768, "(before)").is_ok());
}

#[test]
fn macro_slot_first_write_checks_bytes_and_recovers() {
    reject_macro_slot_copy(262144, 4 << 20);
}

#[test]
fn macro_slot_first_write_checks_work_and_recovers() {
    reject_macro_slot_copy(4 << 20, 32768);
}

#[test]
fn interaction_record_descriptors_survive_sibling_declarations_and_failed_submissions() {
    let mut vm = crate::Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(import (rnrs)) (define-record-type root-record (fields x))")
        .unwrap();
    vm.eval("(define-record-type first (parent root-record) (fields y))")
        .unwrap();
    assert!(
        vm.eval("(define-record-type second (parent absent) (fields))")
            .is_err()
    );
    vm.eval("(define-record-type second (parent root-record) (fields))")
        .unwrap();
    let result = vm.eval("(list (eq? (record-type-descriptor root-record) (record-type-descriptor first)) (eq? (record-type-descriptor root-record) (record-type-parent (record-type-descriptor second))) (root-record-x (make-second 42)) (first-y (make-first 21 22)))").unwrap();
    assert_eq!(result.values, ["(#f #t 42 22)"]);
}
