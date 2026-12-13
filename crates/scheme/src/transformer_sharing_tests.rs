use super::*;

fn realm() -> Realm {
    let transformer = syntax_rules::Transformer::enumeration(
        vec!["name".repeat(16384)],
        Some("runtime".repeat(8192)),
    )
    .unwrap();
    let mut realm = Realm::default();
    realm
        .macros
        .prepare_write(1, &Expansion::default())
        .unwrap()
        .push(Some(transformer.into()));
    realm
}

#[test]
fn macro_invocation_handle_shares_immutable_definition() {
    let realm = realm();
    let original = realm.macros[0].as_ref().unwrap();
    let invocation = realm.macros[0].clone().unwrap();
    assert!(
        core::ptr::eq(&**original, &*invocation),
        "Macro invocation cloned its entire immutable definition"
    );
}

#[test]
fn realm_snapshot_shares_immutable_transformer_storage() {
    let realm = realm();
    let snapshot = realm.clone();
    assert!(
        core::ptr::eq(
            &**realm.macros[0].as_ref().unwrap(),
            &**snapshot.macros[0].as_ref().unwrap()
        ),
        "Realm snapshot cloned its entire immutable definition"
    );
}

#[test]
fn snapshot_survives_original_macro_slot_replacement() {
    let mut realm = realm();
    let snapshot = realm.clone();
    let before = &**snapshot.macros[0].as_ref().unwrap() as *const _;
    realm
        .macros
        .prepare_write(0, &Expansion::default())
        .unwrap()[0] = None;
    let cloned = snapshot.clone();
    assert!(cloned.macros[0].is_some());
    assert!(
        core::ptr::eq(before, &**cloned.macros[0].as_ref().unwrap()),
        "Snapshot macro storage was not retained by sharing"
    );
}

#[test]
fn interactive_redefinition_keeps_old_macro_closure_hygiene() {
    let mut vm = crate::Vm::default();
    let result = vm.eval("(import (rnrs)) (define-syntax m (syntax-rules () ((_ x) (+ x 1)))) (define (old x) (m x)) (old 41)").unwrap();
    assert_eq!(result.values, ["42"]);
    let result = vm
        .eval("(define-syntax m (syntax-rules () ((_ x) (+ x 100)))) (list (old 1) (m 1))")
        .unwrap();
    assert_eq!(result.values, ["(2 101)"]);
}

fn identifier() -> Identifier {
    Identifier {
        source: None,
        name: "x".into(),
        key: "x/1".into(),
        binding: IdentifierBinding::Unbound("x".into()),
        reference: None,
        definition: Some(DefinitionReference {
            key: "x/definition".into(),
            regions: vec![9, 1, 0],
        }),
    }
}

#[test]
fn identifier_resolution_keeps_first_existing_region_and_fallback() {
    let mut realm = Realm::default();
    for region in [
        [(
            "x/definition".into(),
            IdentifierBinding::Standard("first".into()),
        )]
        .into(),
        [(
            "x/definition".into(),
            IdentifierBinding::Runtime("second".into()),
        )]
        .into(),
    ] {
        realm.append_region(region, &Expansion::default()).unwrap();
    }
    let mut id = identifier();
    assert_eq!(
        realm.resolve_identifier_ref(&id),
        &IdentifierBinding::Runtime("second".into())
    );
    id.definition.as_mut().unwrap().regions = vec![9];
    assert_eq!(realm.resolve_identifier_ref(&id), &id.binding);
    id.definition = None;
    assert_eq!(realm.resolve_identifier_ref(&id), &id.binding);
}

#[test]
fn independent_identifier_resolution_does_not_change_binding_regions() {
    let mut realm = Realm::default();
    realm
        .append_region(
            [("x/definition".into(), IdentifierBinding::Macro(7))].into(),
            &Expansion::default(),
        )
        .unwrap();
    let id = identifier();
    assert_eq!(
        realm.resolve_identifier_ref(&id),
        &IdentifierBinding::Macro(7)
    );
    assert_eq!(realm.binding_regions.len(), 1);
    assert_eq!(realm.binding_regions[0].len(), 1);
    assert_eq!(id.binding, IdentifierBinding::Unbound("x".into()));
}
