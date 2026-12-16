use super::*;
use crate::compiler::{Expansion, ScopeBindings, SyntaxScope};
use crate::{Limits, ResourceLimits, resources::ResourceBudget};
use alloc::{collections::BTreeSet, vec};

use crate::compiler::tests::compiler;

fn expansion(allocation: u64, work: u64) -> Expansion {
    let mut expansion = Expansion::default();
    expansion.budget = Some(
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: allocation,
            work_units: work,
            source_bytes: 0,
            snapshot_bytes: 0,
        })
        .unwrap(),
    );
    expansion
}

fn refused(datum: Datum, allocation: u64, work: u64) {
    let limits = Limits::default();
    let mut expansion = expansion(allocation, work);
    let mut compiler = compiler(&limits, &mut expansion);
    let pattern = Pattern::Variable("x".into());
    let mut captures = Captures::default();
    assert!(matches(&mut compiler, &pattern, &datum, &mut captures,).unwrap());
    let Capture::One(Input::Datum(input)) = captures["x"] else {
        panic!("missing capture")
    };
    assert!(core::ptr::eq(input, &datum));
    let transformer = Transformer::enumeration(Vec::new(), None).unwrap();
    let rule = Rule {
        pattern: Pattern::Any,
        template: Datum::symbol("x"),
        dimensions: NameTable::new(),
    };
    let mut state = TemplateState {
        rule: &rule,
        captures: &captures,
        path: Vec::new(),
        introduced: NameTable::new(),
    };
    let error = transformer
        .render(&mut compiler, &rule.template, false, 0, &mut state)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
}

#[test]
fn wide_macro_copy_charges_each_owned_node_and_reuses_the_cursor_storage() {
    let limits = Limits::default();
    let usage = |width| {
        let mut expansion = expansion(1 << 20, 1 << 20);
        let compiler = compiler(&limits, &mut expansion);
        let input = vec![Datum::Boolean(false, None); width];
        copy_work::forms(&compiler, &input, None).unwrap();
        expansion.budget.unwrap().usage()
    };
    let small = usage(1);
    let wide = usage(1025);
    assert_eq!(wide.allocation_bytes - small.allocation_bytes, 1024 * 96);
    assert!(wide.work_units - small.work_units >= 1024);
}

#[test]
fn quasiquote_folding_in_separate_compilers_consumes_the_shared_work_budget() {
    let limits = Limits::default();
    let mut expansion = expansion(4096, 5);
    let tail = Datum::Constant(crate::Datum::list(vec![crate::Datum::Boolean(false); 2]));
    let head = Datum::Constant(crate::Datum::Boolean(true));
    let mut first = compiler(&limits, &mut expansion);
    first.qq_cons(head.clone(), tail.clone()).unwrap();
    let mut second = compiler(&limits, &mut expansion);
    let error = second.qq_cons(head, tail).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Work budget exhausted");
    assert_eq!(expansion.budget.unwrap().usage().work_units, 3);
}

#[test]
fn literal_string_capture_checks_allocation_before_copy() {
    refused(
        Datum::Literal(crate::Datum::String("a".repeat(65536)), None),
        4096,
        1_000_000,
    );
}

#[test]
fn literal_string_capture_checks_work_before_copy() {
    refused(
        Datum::Literal(crate::Datum::String("a".repeat(65536)), None),
        1 << 20,
        64,
    );
}

#[test]
fn nested_capture_cannot_hide_owned_literal_storage() {
    refused(
        Datum::Vector(
            vec![Datum::Literal(
                crate::Datum::Bytevector(vec![1; 65536]),
                None,
            )],
            None,
        ),
        4096,
        1_000_000,
    );
}

#[test]
fn repetition_keeps_existing_captures_in_place_with_a_small_budget() {
    let limits = Limits::default();
    let mut expansion = expansion(4096, 1_000_000);
    let mut compiler = compiler(&limits, &mut expansion);
    let mut captures = Captures::default();
    let datum = Datum::Literal(crate::Datum::String("a".repeat(65536)), None);
    captures
        .insert_owned(
            "retained",
            Capture::Many(vec![Capture::One(Input::Datum(&datum)); 128]),
        )
        .unwrap();
    let matched = sequence_match(
        &mut compiler,
        &[(Pattern::Any, true)],
        None,
        &[],
        None,
        &mut captures,
    )
    .unwrap();
    assert!(matched);
    let Capture::Many(items) = &captures["retained"] else {
        panic!("capture changed")
    };
    assert_eq!(items.len(), 128);
    assert!(
        items
            .iter()
            .all(|v| matches!(v,Capture::One(Input::Datum(d)) if core::ptr::eq(*d,&datum)))
    );
}

#[test]
fn constant_pattern_scan_and_conversion_check_work_before_copy() {
    let limits = Limits::default();
    let mut expansion = expansion(1 << 20, 64);
    let mut compiler = compiler(&limits, &mut expansion);
    let text = "a".repeat(65536);
    let pattern = Pattern::Constant(crate::Datum::String(text.clone()));
    let datum = Datum::Literal(crate::Datum::String(text), None);
    let error = matches(&mut compiler, &pattern, &datum, &mut Captures::default()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
}

#[test]
fn ordinary_variable_capture_preserves_value_and_source() {
    let limits = Limits::default();
    let mut expansion = expansion(1 << 20, 1_000_000);
    let mut compiler = compiler(&limits, &mut expansion);
    let datum = Datum::List(
        vec![Datum::Literal(crate::Datum::String("ok".into()), None)],
        None,
        Some(crate::SourceSpan::synthetic("input", 0, 4, 1, 1)),
    );
    let pattern = Pattern::Variable("x".into());
    let mut captures = Captures::default();
    assert!(matches(&mut compiler, &pattern, &datum, &mut captures).unwrap());
    let Capture::One(Input::Datum(copy)) = &captures["x"] else {
        panic!("missing capture")
    };
    assert_eq!(copy.runtime().unwrap(), datum.runtime().unwrap());
    assert_eq!(copy.source(), datum.source());
    let Pattern::Variable(name) = &pattern else {
        unreachable!()
    };
    let (key, _) = captures.entry_at(0).unwrap();
    assert!(core::ptr::eq(*key, name.as_str()));
}

#[test]
fn cancelled_capture_does_not_mutate_map_or_spend_allocation() {
    let limits = Limits::default();
    let mut expansion = expansion(1 << 20, 1_000_000);
    expansion.cancellation.cancel();
    let mut compiler = compiler(&limits, &mut expansion);
    let pattern = Pattern::Variable("x".into());
    let mut captures = Captures::default();
    let error = matches(
        &mut compiler,
        &pattern,
        &Datum::Boolean(true, None),
        &mut captures,
    )
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(captures.is_empty());
    assert_eq!(
        compiler
            .expansion
            .budget
            .as_ref()
            .unwrap()
            .usage()
            .allocation_bytes,
        0
    );
}

#[test]
fn empty_repetition_still_charges_pattern_variable_scan() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 12);
    let mut c = compiler(&limits, &mut owner);
    let pattern = Pattern::Vector((0..128).map(|_| (Pattern::Any, false)).collect());
    let result = sequence_match(
        &mut c,
        &[(pattern, true)],
        None,
        &[],
        None,
        &mut Captures::default(),
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
}

#[test]
fn repeated_template_variable_list_respects_storage_limit() {
    let limits = Limits::default();
    let mut owner = expansion(32, 1_000_000);
    let mut c = compiler(&limits, &mut owner);
    let mut transformer = Transformer::enumeration(Vec::new(), None).unwrap();
    transformer.ellipsis.push("...".into());
    let dims = NameTable::from([("x".into(), 1)]);
    let element = Datum::Vector(vec![Datum::symbol("x"); 64], None);
    let template = Datum::List(vec![element, Datum::symbol("...")], None, None);
    assert_eq!(
        transformer
            .validate(&mut c, &template, &dims, 0, false, 0)
            .unwrap_err()
            .kind,
        ErrorKind::Resource
    );
}

#[test]
fn nested_empty_vectors_charge_template_output_slots() {
    let limits = Limits::default();
    let mut owner = expansion(32, 1_000_000);
    let mut c = compiler(&limits, &mut owner);
    let transformer = Transformer::enumeration(Vec::new(), None).unwrap();
    let rule = Rule {
        pattern: Pattern::Any,
        template: Datum::Vector(vec![], None),
        dimensions: NameTable::new(),
    };
    let mut state = TemplateState {
        rule: &rule,
        captures: &Captures::default(),
        path: Vec::new(),
        introduced: NameTable::new(),
    };
    let template = Datum::Vector(vec![Datum::Vector(vec![], None); 64], None);
    assert_eq!(
        transformer
            .render(&mut c, &template, false, 0, &mut state)
            .unwrap_err()
            .kind,
        ErrorKind::Resource
    );
}

fn rendering_fixture(template: Datum, binding: IdentifierBinding) -> (Transformer, Rule) {
    let mut transformer = Transformer::enumeration(Vec::new(), None).unwrap();
    transformer
        .definitions
        .try_set("k".into(), binding, "binding")
        .unwrap();
    (
        transformer,
        Rule {
            pattern: Pattern::Any,
            template,
            dimensions: NameTable::new(),
        },
    )
}

fn introduced_display(name: String) -> Datum {
    Datum::Identifier(Box::new(Identifier {
        name,
        key: "k".into(),
        binding: IdentifierBinding::Macro(0),
        reference: None,
        definition: None,
        source: None,
    }))
}

#[test]
fn collected_identifier_retains_one_charged_binding_for_repeated_key() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let mut first = introduced_display("alias".into());
    let Datum::Identifier(id) = &mut first else {
        unreachable!()
    };
    id.binding = IdentifierBinding::Runtime("b".repeat(32768));
    let mut items = vec![Datum::symbol("k"); 257];
    items[0] = first;
    let mut defs = NameTable::new();
    let mut dots = Vec::new();
    collect_identifiers(&c, &Datum::Vector(items, None), &mut defs, &mut dots).unwrap();
    assert_eq!(defs.len(), 1);
    assert_eq!(
        *defs.get("k").unwrap(),
        IdentifierBinding::Runtime("b".repeat(32768))
    );
    let usage = c.expansion.budget.as_ref().unwrap().usage();
    assert!(
        usage.allocation_bytes >= 32768 && usage.allocation_bytes < 65536,
        "{usage:?}"
    );
    assert!(usage.work_units >= 32768 + 257, "{usage:?}");
}

#[test]
fn collected_identifier_visits_nonidentifiers_and_dotted_tails() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let tree = Datum::List(
        vec![Datum::Boolean(false, None); 1024],
        Some(Box::new(Datum::symbol("tail"))),
        None,
    );
    let mut defs = NameTable::new();
    collect_identifiers(&c, &tree, &mut defs, &mut Vec::new()).unwrap();
    assert!(defs.contains_key("tail"));
    assert!(c.expansion.budget.as_ref().unwrap().usage().work_units >= 1026);
}

#[test]
fn collected_identifier_refuses_long_name_before_retaining_it() {
    let limits = Limits::default();
    let mut owner = expansion(512, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let mut datum = introduced_display("alias".into());
    let Datum::Identifier(id) = &mut datum else {
        unreachable!()
    };
    id.binding = IdentifierBinding::Runtime("b".repeat(32768));
    let mut defs = NameTable::new();
    let err = collect_identifiers(&c, &datum, &mut defs, &mut Vec::new()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);
    assert!(defs.is_empty());
}

#[test]
fn collected_identifier_keeps_first_binding_and_later_ellipsis_binding() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let first = introduced_display("runtime".into());
    let mut later = introduced_display("ellipsis".into());
    let Datum::Identifier(id) = &mut later else {
        unreachable!()
    };
    id.binding = IdentifierBinding::Syntax("...".into());
    let mut defs = NameTable::new();
    let mut dots = Vec::new();
    collect_identifiers(
        &c,
        &Datum::Vector(vec![first, later.clone(), later], None),
        &mut defs,
        &mut dots,
    )
    .unwrap();
    assert_eq!(*defs.get("k").unwrap(), IdentifierBinding::Macro(0));
    assert_eq!(dots, ["k"]);
}

#[test]
fn definition_binding_comparison_charges_distinct_equal_text_without_allocating() {
    let limits = Limits::default();
    let mut owner = expansion(1, 4096);
    let mut c = compiler(&limits, &mut owner);
    let mut datum = introduced_display("alias".into());
    let Datum::Identifier(id) = &mut datum else {
        unreachable!()
    };
    id.binding = IdentifierBinding::Runtime("name".repeat(2048));
    c.globals
        .set("k", (), &crate::Cancellation::default())
        .unwrap();
    c.global_slots.insert("k".into(), "name".repeat(2048));
    assert_eq!(
        c.definition_reference(&datum).unwrap_err().kind,
        ErrorKind::Resource
    );
    c.expansion.attach_budget(expansion(1, 65536).budget);
    assert!(c.definition_reference(&datum).unwrap().is_none());
    assert_eq!(
        c.expansion
            .budget
            .as_ref()
            .unwrap()
            .usage()
            .allocation_bytes,
        0
    );
}

#[test]
fn template_reference_table_charges_one_retained_origin_and_visits_duplicates() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let mut origin = introduced_display("display".into());
    let Datum::Identifier(id) = &mut origin else {
        unreachable!()
    };
    id.definition = Some(DefinitionReference {
        key: "r".repeat(4096),
        regions: vec![7; 2048],
    });
    let mut forms = vec![Datum::symbol("k"); 513];
    forms[0] = origin;
    let refs = template_references(&c, &forms).unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs.get("k").unwrap().regions.len(), 2048);
    let usage = c.expansion.budget.as_ref().unwrap().usage();
    let payload = 4096 + 2048 * core::mem::size_of::<usize>() as u64;
    assert!(
        usage.allocation_bytes >= payload && usage.allocation_bytes < payload * 2,
        "one retained origin must be charged, observed {usage:?}"
    );
    assert!(usage.work_units >= 513);
}

#[test]
fn template_reference_table_skips_missing_origin_and_keeps_first_valid_scope() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    c.macro_scopes[0].region = Some(4);
    let forms = [
        introduced_display("missing".into()),
        Datum::symbol("k"),
        introduced_display("later".into()),
    ];
    let refs = template_references(&c, &forms).unwrap();
    assert_eq!(refs.get("k").unwrap().key, "k");
    assert_eq!(refs.get("k").unwrap().regions, [4]);
}

#[test]
fn template_reference_table_rejects_copy_and_recovers() {
    let limits = Limits::default();
    let mut owner = expansion(128, 1 << 20);
    let c = compiler(&limits, &mut owner);
    let form = Datum::symbol(&"x".repeat(4096));
    let item = core::slice::from_ref(&form);
    assert_eq!(
        template_references(&c, item).unwrap_err().kind,
        ErrorKind::Resource
    );
    let mut owner = expansion(1 << 20, 1 << 20);
    assert_eq!(
        template_references(&compiler(&limits, &mut owner), item)
            .unwrap()
            .len(),
        1
    );
}

fn rendering_refused(transformer: Transformer, rule: Rule, allocation: u64, work: u64) {
    let limits = Limits::default();
    let mut owner = expansion(allocation, work);
    let mut c = compiler(&limits, &mut owner);
    let outcome = transformer.apply(&mut c, &rule, &Datum::Boolean(true, None));
    assert!(matches!(outcome, Err(e) if e.kind==ErrorKind::Resource));
    assert!(
        c.introductions.is_empty()
            && c.introduction_contexts.is_empty()
            && c.identifiers.is_empty()
    );
}

#[test]
fn template_identity_long_display_is_reserved_before_publication() {
    let (t, r) = rendering_fixture(
        introduced_display("a".repeat(8192)),
        IdentifierBinding::Macro(0),
    );
    rendering_refused(t, r, 1024, 1_000_000);
}

#[test]
fn template_identity_long_binding_has_copy_work() {
    let (t, r) = rendering_fixture(
        Datum::symbol("k"),
        IdentifierBinding::Runtime("b".repeat(8192)),
    );
    rendering_refused(t, r, 1 << 20, 64);
}

#[test]
fn template_identity_definition_scope_counts_owned_regions() {
    let (mut t, r) = rendering_fixture(Datum::symbol("k"), IdentifierBinding::Macro(0));
    t.definition_references
        .try_set(
            "k".into(),
            DefinitionReference {
                key: "d".into(),
                regions: vec![7; 4096],
            },
            "reference",
        )
        .unwrap();
    rendering_refused(t, r, 1024, 1_000_000);
}

#[test]
fn template_identity_reuses_one_key_within_expansion_only() {
    let (t, r) = rendering_fixture(
        Datum::Vector(vec![Datum::symbol("k"), Datum::symbol("k")], None),
        IdentifierBinding::Runtime("slot".into()),
    );
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1_000_000);
    let mut c = compiler(&limits, &mut owner);
    let mut groups = Vec::new();
    for _ in 0..2 {
        let Some(Datum::Vector(items, _)) =
            t.apply(&mut c, &r, &Datum::Boolean(true, None)).unwrap()
        else {
            panic!("missing output")
        };
        let [Datum::Identifier(a), Datum::Identifier(b)] = items.as_slice() else {
            panic!("missing identifiers")
        };
        assert_eq!(a.key, b.key);
        assert_eq!(a.name, "k");
        assert_eq!(a.binding, IdentifierBinding::Runtime("slot".into()));
        groups.push(a.key.clone());
    }
    assert_ne!(groups[0], groups[1]);
    assert_eq!(c.introductions.iter().count(), 2);
    assert_eq!(c.introduction_contexts.len(), 2);
}

#[test]
fn compiler_generated_guard_checks_allocation_before_first_name() {
    let limits = Limits::default();
    let mut owner = expansion(1, 10000);
    let mut c = compiler(&limits, &mut owner);
    let spec = Datum::list(vec![Datum::symbol("condition")]);
    let result = c.lower_guard(&[spec, Datum::Boolean(true, None)]);
    assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
    assert!(c.identifiers.is_empty());
    assert_eq!(c.fresh, 0);
}

#[test]
fn compiler_generated_do_charges_collisions_and_preserves_existing_names() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 600);
    let mut c = compiler(&limits, &mut owner);
    for id in 0..200 {
        c.identifiers
            .insert_owned(alloc::format!("\0generated/{id}"), ())
            .unwrap();
    }
    let result = c.lower_do(&[
        Datum::list(vec![]),
        Datum::list(vec![Datum::Boolean(true, None)]),
    ]);
    assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
    assert_eq!(c.identifiers.iter().count(), 200);
    assert!((1..200).contains(&c.fresh));
}

#[test]
fn template_identity_collision_retries_stop_before_inserting_a_name() {
    let (t, r) = rendering_fixture(Datum::symbol("k"), IdentifierBinding::Macro(0));
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 600);
    let mut c = compiler(&limits, &mut owner);
    for id in 0..200 {
        c.identifiers
            .insert_owned(alloc::format!("\0generated/{id}"), ())
            .unwrap();
    }
    let result = t.apply(&mut c, &r, &Datum::Boolean(true, None));
    assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
    assert_eq!(c.identifiers.iter().count(), 200);
    assert!(c.introductions.is_empty() && c.introduction_contexts.is_empty());
    assert!(c.fresh > 0 && c.fresh < 200);
}

#[test]
fn template_identity_different_names_share_the_first_introduction_group() {
    let (mut t, r) = rendering_fixture(
        Datum::Vector(
            vec![Datum::symbol("k"), Datum::symbol("a"), Datum::symbol("z")],
            None,
        ),
        IdentifierBinding::Macro(0),
    );
    for name in ["a", "z"] {
        t.definitions
            .try_set(
                name.into(),
                IdentifierBinding::Runtime(name.into()),
                "definition",
            )
            .unwrap();
    }
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1_000_000);
    let mut c = compiler(&limits, &mut owner);
    let Some(Datum::Vector(items, _)) = t.apply(&mut c, &r, &Datum::Boolean(true, None)).unwrap()
    else {
        panic!("missing vector")
    };
    let [
        Datum::Identifier(first),
        Datum::Identifier(second),
        Datum::Identifier(third),
    ] = items.as_slice()
    else {
        panic!("missing identities")
    };
    assert_ne!(first.key, second.key);
    assert_ne!(second.key, third.key);
    assert!(
        c.introductions
            .iter()
            .map(|(_, binding)| binding)
            .all(|(_, group)| group == &first.key)
    );
    assert_eq!(c.introduction_contexts.len(), 1);
}

fn large_wrapper_literal() -> Datum {
    Datum::Literal(crate::Datum::String("x".repeat(32_768)), None)
}

#[test]
fn staged_input_survives_begin_splicing_and_generated_forms() {
    let mut vm = crate::Vm::default();
    vm.enable_interaction().unwrap();
    let source = "(define n 0)
                  (define-syntax digit (syntax-rules () ((_ x) (set! n (+ (* 10 n) x)))))
                  (set! n 1)
                  (begin (digit 2) (begin (set! n (+ (* n 10) 3))))
                  (digit 4)
                  (set! n (+ (* 10 n) 5))
                  n";
    assert_eq!(vm.eval(source).unwrap().values, ["12345"]);
    let error = vm
        .eval_named("bad.ss", "(begin (digit 0))\n(if)")
        .unwrap_err();
    assert_eq!(error.span.unwrap().line, 2);
    assert_eq!(vm.eval("n").unwrap().values, ["12345"]);
}

fn pending_body(scope_depth: usize) -> crate::compiler::BodyExpansion {
    crate::compiler::BodyExpansion {
        scope_depth,
        forms: Vec::new(),
        declared: crate::name_table::NameTable::new(),
        definitions: crate::name_table::NameTable::new(),
        syntax_definitions: crate::name_table::NameTable::new(),
        expression: false,
        local: false,
    }
}

#[test]
fn body_scope_staging_charges_retained_literal_before_publishing_form() {
    let limits = Limits::default();
    let literal = large_wrapper_literal();
    for (bytes, work) in [(4096, 1 << 20), (1 << 20, 1000)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        let mut body = pending_body(c.macro_scopes.len());
        let result = c.expand_body_forms(core::slice::from_ref(&literal), &mut body, 0, None);
        assert!(matches!(result,Err(e) if e.kind==ErrorKind::Resource));
        assert!(body.forms.is_empty());
    }
}

#[test]
fn body_scope_staging_retains_only_nested_bindings_and_checks_copy_cost() {
    let limits = Limits::default();
    let mut owner = expansion(8192, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    c.macro_scopes[0]
        .bindings
        .set(&"parent".repeat(8192), 0, &crate::Cancellation::default())
        .unwrap();
    let mut body = pending_body(c.macro_scopes.len());
    c.expand_body_forms(&[Datum::Boolean(true, None)], &mut body, 0, None)
        .unwrap();
    assert!(body.forms[0].1.is_empty());
    let mut inner = SyntaxScope::default();
    inner
        .bindings
        .set(&"child".repeat(8192), 1, &crate::Cancellation::default())
        .unwrap();
    c.macro_scopes.push(inner);
    assert!(
        matches!(c.expand_body_forms(&[Datum::Boolean(false, None)],&mut body,0,None),Err(e) if e.kind==ErrorKind::Resource)
    );
    assert_eq!(body.forms.len(), 1);
    c.expansion.budget = expansion(1 << 20, 1 << 20).budget;
    c.expand_body_forms(&[Datum::Boolean(false, None)], &mut body, 0, None)
        .unwrap();
    assert_eq!(body.forms[1].1.len(), 1);
    assert!(
        body.forms[1].1[0]
            .bindings
            .iter()
            .eq(c.macro_scopes[1].bindings.iter())
    );
}

#[test]
fn body_scope_compilation_failure_restores_outer_macro_frame() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    let form = Datum::list(vec![
        Datum::Core("let-syntax"),
        Datum::list(Vec::new()),
        Datum::list(vec![Datum::Core("if")]),
    ]);
    assert!(c.body_region(0, &[form], false).is_err());
    assert_eq!(c.macro_scopes.len(), 1);
    c.body_region(0, &[Datum::Boolean(true, None)], false)
        .unwrap();
    assert_eq!(c.macro_scopes.len(), 1);
}

fn scope_dimensions(c: &Compiler<'_>) -> (usize, usize, usize, usize) {
    (
        c.scopes.len(),
        c.record_scopes.len(),
        c.macro_scopes.len(),
        c.realm.binding_regions.len(),
    )
}

#[test]
fn scope_construction_flat_macro_match_preserves_steps_and_capture_order() {
    let limits = Limits::default();
    let mut owner = expansion(8 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    let width = 2048;
    let mut patterns: Vec<_> = (0..width).map(|_| (Pattern::Any, false)).collect();
    let mut data = vec![Datum::Boolean(true, None); width];
    let mut captured = Captures::default();
    assert!(sequence_match(&mut c, &patterns, None, &data, None, &mut captured).unwrap());
    assert_eq!(c.expansion_work, 2 * width + 1);
    drop(captured);
    let mut captured = Captures::default();
    patterns.push((Pattern::Variable("many".into()), true));
    patterns.push((Pattern::Constant(crate::Datum::Boolean(false)), false));
    data.extend([
        Datum::Boolean(true, None),
        Datum::Boolean(true, None),
        Datum::Boolean(false, None),
    ]);
    let tail = Pattern::Variable("tail".into());
    let end = Datum::symbol("end");
    assert!(
        sequence_match(
            &mut c,
            &patterns,
            Some(&tail),
            &data,
            Some(&end),
            &mut captured
        )
        .unwrap()
    );
    assert!(
        matches!(&captured["many"], Capture::Many(items) if items.len()==2 && items.iter().all(|v| matches!(v,Capture::One(Input::Datum(Datum::Boolean(true, None))))))
    );
    assert!(
        matches!(&captured["tail"], Capture::One(Input::Datum(v)) if v.as_symbol()==Some("end"))
    );
}

#[test]
fn scope_construction_rejects_without_publishing_frames_or_fresh_names() {
    let limits = Limits::default();
    for (bytes, work) in [(1, 1 << 20), (128, 1 << 20), (1 << 20, 20)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        let original = scope_dimensions(&c);
        let name = "p".repeat(128);
        let result = c.push_scope(BTreeSet::from([name]));
        assert!(matches!(result,Err(e) if e.kind==ErrorKind::Resource));
        assert_eq!(scope_dimensions(&c), original);
        assert_eq!(c.fresh, 0);
        assert!(c.identifiers.is_empty());
        c.expansion.budget = expansion(1 << 20, 1 << 20).budget;
        c.push_scope(BTreeSet::from([String::from("r")])).unwrap();
        assert_eq!(c.slot_ref("r"), "\0generated/0");
        c.pop_scope();
        assert_eq!(c.scopes.len(), original.0);
    }
}

#[test]
fn scope_construction_cancellation_leaves_assigned_and_macro_scopes_unchanged() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1 << 20);
    owner.cancellation.cancel();
    let mut c = compiler(&limits, &mut owner);
    let original = scope_dimensions(&c);
    assert!(
        matches!(c.push_assigned_scope(ScopeBindings::default()),Err(e) if e.kind==ErrorKind::Cancelled)
    );
    assert_eq!(scope_dimensions(&c), original);
    assert!(
        matches!(c.local_syntax(0,&[Datum::list(Vec::new()), Datum::Boolean(true, None)],false,false,0),Err(e) if e.kind==ErrorKind::Cancelled)
    );
    assert_eq!(scope_dimensions(&c), original);
}

#[test]
fn scope_construction_charges_collision_search_and_recovers_without_skipped_identity() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 100);
    let mut c = compiler(&limits, &mut owner);
    for id in 0..32 {
        c.identifiers
            .insert_owned(alloc::format!("\0generated/{id}"), ())
            .unwrap();
    }
    let initial = scope_dimensions(&c);
    assert!(
        matches!(c.push_scope(BTreeSet::from([String::from("x")])),Err(e) if e.kind==ErrorKind::Resource)
    );
    assert_eq!(scope_dimensions(&c), initial);
    assert_eq!(c.fresh, 0);
    assert_eq!(c.identifiers.iter().count(), 32);
    c.expansion.budget = expansion(1 << 20, 1 << 20).budget;
    c.push_scope(BTreeSet::from([String::from("x")])).unwrap();
    assert_eq!(c.slot_ref("x"), "\0generated/32");
    assert_eq!(c.identifiers.iter().count(), 33);
}

fn expansion_use_frame() -> crate::compiler::ExpansionUses {
    crate::compiler::ExpansionUses {
        runtime_depth: 0,
        macro_depth: 0,
        names: crate::name_table::NameTable::new(),
    }
}

#[test]
fn expansion_use_long_spelling_is_reserved_for_each_region_before_publication() {
    let limits = Limits::default();
    let input = introduced_display("r".repeat(4096));
    for (bytes, work) in [(6000, 1 << 20), (1 << 20, 6000)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        c.binding_uses
            .extend([expansion_use_frame(), expansion_use_frame()]);
        assert!(
            matches!(c.remember_expansion_use(&input), Err(e) if e.kind == ErrorKind::Resource)
        );
        assert!(c.binding_uses.iter().all(|frame| frame.names.is_empty()));
    }
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    c.binding_uses
        .extend([expansion_use_frame(), expansion_use_frame()]);
    c.remember_expansion_use(&input).unwrap();
    assert!(
        c.binding_uses
            .iter()
            .all(|frame| frame.names.get("k").unwrap().len() == 4096)
    );
    let before = c.expansion.budget.as_ref().unwrap().usage();
    c.remember_expansion_use(&input).unwrap();
    assert_eq!(
        before.allocation_bytes,
        c.expansion
            .budget
            .as_ref()
            .unwrap()
            .usage()
            .allocation_bytes
    );
}

#[test]
fn expansion_use_scope_search_charges_work_and_keeps_local_bindings_private() {
    let limits = Limits::default();
    let mut input = introduced_display("local".into());
    if let Datum::Identifier(id) = &mut input {
        id.binding = IdentifierBinding::Runtime("z".repeat(256));
    }
    for (work, success) in [(100, false), (1 << 20, true)] {
        let mut owner = expansion(1 << 20, work);
        let mut c = compiler(&limits, &mut owner);
        let mut scope = ScopeBindings::default();
        for index in 0..20 {
            scope
                .insert(alloc::format!("a{index}"), "a".repeat(256))
                .unwrap();
        }
        scope.insert("last".into(), "z".repeat(256)).unwrap();
        c.scopes.push(scope);
        c.binding_uses.push(expansion_use_frame());
        let observed = c.remember_expansion_use(&input);
        if success {
            observed.unwrap();
        } else {
            assert!(matches!(observed,Err(e) if e.kind==ErrorKind::Resource));
        }
        assert!(c.binding_uses[0].names.is_empty());
    }
}

fn template_source(kind: &str, template: Datum) -> Datum {
    match kind {
        "rules" => Datum::list(vec![
            Datum::Core("syntax-rules"),
            Datum::list(Vec::new()),
            Datum::list(vec![Datum::list(vec![Datum::symbol("m")]), template]),
        ]),
        "getter" => Datum::list(vec![Datum::Core("identifier-syntax"), template]),
        "setter" => Datum::list(vec![
            Datum::Core("identifier-syntax"),
            Datum::list(vec![Datum::symbol("m"), Datum::Boolean(true, None)]),
            Datum::list(vec![
                Datum::list(vec![
                    Datum::Core("set!"),
                    Datum::symbol("m"),
                    Datum::symbol("value"),
                ]),
                template,
            ]),
        ]),
        _ => unreachable!(),
    }
}

fn verify_retained_template(kind: &str) {
    let source = template_source(kind, large_wrapper_literal());
    let limits = Limits::default();
    for (bytes, work) in [(8192, 1 << 20), (1 << 20, 2048)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        assert_eq!(
            Transformer::parse(&mut c, &source).unwrap_err().kind,
            ErrorKind::Resource
        );
    }
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    let t = Transformer::parse(&mut c, &source).unwrap();
    let stored = match kind {
        "rules" => &t.rules[0],
        "getter" => t.getter.as_ref().unwrap(),
        "setter" => t.setter.as_ref().unwrap(),
        _ => unreachable!(),
    };
    assert!(
        matches!(&stored.template, Datum::Literal(crate::Datum::String(s), _) if s.len() == 32768)
    );
    let usage = c.expansion.budget.as_ref().unwrap().usage();
    assert!(usage.allocation_bytes >= 32768 && usage.work_units >= 32768);
}

#[test]
fn retained_template_syntax_rules_checks_storage_and_work() {
    verify_retained_template("rules");
}

#[test]
fn retained_template_identifier_getter_checks_storage_and_work() {
    verify_retained_template("getter");
}

#[test]
fn retained_template_identifier_setter_checks_storage_and_work() {
    verify_retained_template("setter");
}

#[test]
fn syntax_datum_budget_reserves_large_literals_before_copy_and_allows_retry() {
    let limits = Limits::default();
    let datum = large_wrapper_literal();
    for (bytes, work) in [(4096, 1 << 20), (1 << 20, 1024)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        assert!(matches!(c.syntax_datum(&datum, 0), Err(e) if e.kind == ErrorKind::Resource));
        assert!(matches!(
            c.syntax_datum(&Datum::Boolean(true, None), 0),
            Ok(Datum::Boolean(true, None))
        ));
    }
}

#[test]
fn syntax_datum_budget_charges_both_spelling_and_key_of_resolved_identifier() {
    let limits = Limits::default();
    let input = introduced_display("n".repeat(32768));
    let mut owner = expansion(8192, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    assert!(matches!(c.syntax_datum(&input, 0), Err(e) if e.kind == ErrorKind::Resource));
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    let Datum::Identifier(copied) = c.syntax_datum(&input, 0).unwrap() else {
        panic!("expected identifier");
    };
    let Datum::Identifier(original) = &input else {
        unreachable!()
    };
    assert_eq!(copied.name, original.name);
    assert_eq!(copied.key, original.key);
    assert_eq!(copied.binding, original.binding);
}

#[test]
fn syntax_datum_budget_reserves_wide_output_in_lists_and_vectors() {
    let limits = Limits::default();
    for input in [
        Datum::list(vec![Datum::Boolean(true, None); 256]),
        Datum::Vector(vec![Datum::Boolean(true, None); 256], None),
    ] {
        let mut owner = expansion(2048, 1 << 20);
        let mut c = compiler(&limits, &mut owner);
        assert!(matches!(c.syntax_datum(&input, 0), Err(e) if e.kind == ErrorKind::Resource));
        assert!(matches!(
            c.syntax_datum(&Datum::Boolean(false, None), 0),
            Ok(Datum::Boolean(false, None))
        ));
    }
}

#[test]
fn application_budget_identifier_getter_accounts_for_arguments_and_dotted_tail() {
    let limits = Limits::default();
    let source = template_source("getter", Datum::Boolean(true, None));
    let mut setup = expansion(1 << 20, 1 << 20);
    let t = Transformer::parse(&mut compiler(&limits, &mut setup), &source).unwrap();
    for dotted in [false, true] {
        let call = if dotted {
            Datum::List(
                vec![Datum::symbol("m")],
                Some(Box::new(large_wrapper_literal())),
                None,
            )
        } else {
            Datum::list(vec![Datum::symbol("m"), large_wrapper_literal()])
        };
        for (bytes, work) in [(8192, 1 << 20), (1 << 20, 2048)] {
            let mut owner = expansion(bytes, work);
            let result = t.expand(&mut compiler(&limits, &mut owner), &call);
            assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
        }
        let mut owner = expansion(1 << 20, 1 << 20);
        let Datum::List(xs, tail, _) = t.expand(&mut compiler(&limits, &mut owner), &call).unwrap()
        else {
            panic!("expected application");
        };
        assert!(matches!(xs.first(), Some(Datum::Boolean(true, None))));
        assert_eq!(tail.is_some(), dotted);
        assert!(
            matches!(tail.as_deref().or_else(|| xs.get(1)), Some(Datum::Literal(crate::Datum::String(s), _)) if s.len() == 32768)
        );
    }
}

#[test]
fn application_budget_enum_accounts_for_member_copy_and_lookup_work() {
    let limits = Limits::default();
    let member = "e".repeat(4096);
    let t = Transformer::enumeration(vec![member.clone()], None).unwrap();
    let call = Datum::list(vec![Datum::symbol("member"), Datum::symbol(&member)]);
    for (bytes, work) in [(2048, 1 << 20), (1 << 20, 2048)] {
        let mut owner = expansion(bytes, work);
        assert!(
            matches!(t.expand(&mut compiler(&limits, &mut owner), &call), Err(e) if e.kind == ErrorKind::Resource)
        );
    }
    let mut owner = expansion(1 << 20, 1 << 20);
    assert!(
        matches!(t.expand(&mut compiler(&limits, &mut owner), &call).unwrap(), Datum::Constant(crate::Datum::Symbol(s)) if s == member)
    );

    let names = (0..256).map(|i| alloc::format!("m{i:03}")).collect();
    let t = Transformer::enumeration(names, None).unwrap();
    let call = Datum::list(vec![Datum::symbol("member"), Datum::symbol("m255")]);
    let mut owner = expansion(1 << 20, 100);
    assert!(
        matches!(t.expand(&mut compiler(&limits, &mut owner), &call), Err(e) if e.kind == ErrorKind::Resource)
    );
}

#[test]
fn application_budget_enum_constructor_accounts_for_runtime_slot() {
    let limits = Limits::default();
    let slot = "r".repeat(8192);
    let t = Transformer::enumeration(Vec::new(), Some(slot.clone())).unwrap();
    let call = Datum::list(vec![Datum::symbol("members")]);
    let mut owner = expansion(1024, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    assert!(matches!(t.expand(&mut c, &call), Err(e) if e.kind == ErrorKind::Resource));
    assert!(c.identifiers.is_empty());
    let mut owner = expansion(1 << 20, 1 << 20);
    let result = t.expand(&mut compiler(&limits, &mut owner), &call).unwrap();
    let xs = result.proper().unwrap();
    assert!(
        matches!(&xs[1], Datum::Identifier(id) if id.name == slot && id.binding == IdentifierBinding::Runtime(slot))
    );
    assert!(matches!(&xs[2], Datum::Constant(crate::Datum::List(xs, None)) if xs.is_empty()));
}

#[test]
fn rule_pattern_variable_reserves_both_owned_names_before_insertion() {
    let limits = Limits::default();
    let name = "x".repeat(8192);
    let input = Datum::symbol(&name);
    let mut dimensions = NameTable::new();
    let literals = NameTable::new();
    for (bytes, work) in [(12_288, 1 << 20), (1 << 20, 12_288)] {
        let mut owner = expansion(bytes, work);
        let mut c = compiler(&limits, &mut owner);
        let err = pattern(&mut c, &input, &literals, &mut dimensions, 0, 0, false).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Resource);
        assert!(dimensions.is_empty());
    }
    let mut owner = expansion(1 << 20, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    assert!(
        matches!(pattern(&mut c, &input, &literals, &mut dimensions, 2, 0, false),
        Ok(Pattern::Variable(retained)) if retained == name)
    );
    assert_eq!(dimensions.get(&name), Some(&2));
    let mut owner = expansion(1, 10);
    let mut c = compiler(&limits, &mut owner);
    assert_eq!(
        pattern(&mut c, &input, &literals, &mut dimensions, 0, 0, false)
            .unwrap_err()
            .kind,
        ErrorKind::Syntax
    );
    assert_eq!(dimensions.get(&name), Some(&2));
}

#[test]
fn rule_pattern_literal_reserves_the_resolved_binding_before_copy() {
    let limits = Limits::default();
    let mut owner = expansion(1024, 1 << 20);
    let mut c = compiler(&limits, &mut owner);
    let mut literal = introduced_display("lit".into());
    let Datum::Identifier(id) = &mut literal else {
        unreachable!()
    };
    id.binding = IdentifierBinding::Runtime("r".repeat(32768));
    let literals = NameTable::from([("lit".into(), literal)]);
    assert_eq!(
        pattern(
            &mut c,
            &Datum::symbol("lit"),
            &literals,
            &mut NameTable::new(),
            0,
            0,
            false
        )
        .unwrap_err()
        .kind,
        ErrorKind::Resource
    );
}

#[test]
fn rule_pattern_constant_reserves_payload_before_conversion() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 128);
    let mut c = compiler(&limits, &mut owner);
    assert_eq!(
        pattern(
            &mut c,
            &large_wrapper_literal(),
            &NameTable::new(),
            &mut NameTable::new(),
            0,
            0,
            false
        )
        .unwrap_err()
        .kind,
        ErrorKind::Resource
    );
}

#[test]
fn rule_pattern_sequence_reserves_vector_slots_and_boxed_tail() {
    let limits = Limits::default();
    for value in [
        Datum::Vector(vec![Datum::symbol("_"); 32], None),
        Datum::List(Vec::new(), Some(Box::new(Datum::symbol("_"))), None),
    ] {
        let mut owner = expansion(1, 1 << 20);
        let mut c = compiler(&limits, &mut owner);
        assert_eq!(
            pattern(
                &mut c,
                &value,
                &NameTable::new(),
                &mut NameTable::new(),
                0,
                0,
                false
            )
            .unwrap_err()
            .kind,
            ErrorKind::Resource
        );
    }
}

fn check_wrapper_budget(args: Vec<Datum>, with_syntax: bool, bytes: u64, work: u64) {
    let limits = Limits::default();
    let mut owner = expansion(bytes, work);
    let mut c = compiler(&limits, &mut owner);
    let result = if with_syntax {
        c.with_syntax(&args)
    } else {
        c.syntax_case(&args)
    };
    assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
}

#[test]
fn syntax_wrapper_checks_input_storage() {
    check_wrapper_budget(
        vec![large_wrapper_literal(), Datum::list(vec![])],
        false,
        8192,
        1_000_000,
    );
}

#[test]
fn syntax_wrapper_checks_fender_work() {
    let clause = Datum::list(vec![
        Datum::symbol("_"),
        large_wrapper_literal(),
        Datum::Boolean(true, None),
    ]);
    check_wrapper_budget(
        vec![Datum::Boolean(true, None), Datum::list(vec![]), clause],
        false,
        1 << 20,
        1024,
    );
}

#[test]
fn syntax_wrapper_checks_clause_result_storage() {
    let clause = Datum::list(vec![Datum::symbol("_"), large_wrapper_literal()]);
    check_wrapper_budget(
        vec![Datum::Boolean(true, None), Datum::list(vec![]), clause],
        false,
        8192,
        1_000_000,
    );
}

#[test]
fn syntax_wrapper_checks_each_generated_clause() {
    let clause = Datum::list(vec![Datum::symbol("_"), Datum::Boolean(true, None)]);
    let mut args = vec![Datum::Boolean(true, None), Datum::list(vec![])];
    args.extend(core::iter::repeat_n(clause, 64));
    check_wrapper_budget(args, false, 8192, 1_000_000);
}

#[test]
fn syntax_wrapper_checks_with_syntax_binding() {
    let binding = Datum::list(vec![Datum::symbol("x"), large_wrapper_literal()]);
    check_wrapper_budget(
        vec![Datum::list(vec![binding]), Datum::Boolean(true, None)],
        true,
        8192,
        1_000_000,
    );
}

#[test]
fn syntax_wrapper_checks_with_syntax_body_work() {
    check_wrapper_budget(
        vec![Datum::list(vec![]), large_wrapper_literal()],
        true,
        1 << 20,
        1024,
    );
}

#[test]
fn syntax_wrapper_preserves_clause_validation_order() {
    let limits = Limits::default();
    let mut owner = expansion(8192, 1_000_000);
    let mut c = compiler(&limits, &mut owner);
    let args = vec![
        large_wrapper_literal(),
        Datum::list(vec![]),
        Datum::list(vec![]),
    ];
    assert!(matches!(c.syntax_case(&args),Err(e) if e.kind==ErrorKind::Syntax));
}

#[test]
fn syntax_wrapper_cancelled_before_copy() {
    let limits = Limits::default();
    let mut owner = expansion(1 << 20, 1_000_000);
    owner.cancellation.cancel();
    let mut c = compiler(&limits, &mut owner);
    let args = vec![Datum::list(vec![]), large_wrapper_literal()];
    assert!(matches!(c.with_syntax(&args), Err(e) if e.kind == ErrorKind::Cancelled));
    assert!(c.identifiers.is_empty());
    assert_eq!(
        c.expansion
            .budget
            .as_ref()
            .unwrap()
            .usage()
            .allocation_bytes,
        0
    );
}

#[test]
fn syntax_rules_reverse_names_preserve_repeated_rows_across_pages() {
    let mut vm = crate::Vm::default();
    for width in [31, 32, 33, 65] {
        let words = |prefix: &str| {
            (0..width)
                .rev()
                .map(|n| alloc::format!("{prefix}{n:03}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let names = words("var");
        let literals = words("lit");
        let a = words("a");
        let b = words("b");
        let program = alloc::format!(
            "(let-syntax ((pack (syntax-rules ({literals})
            ((_ {literals} ({names}) ...) '(({names}) ...))
            ((_ . ignored) #f))))
            (pack {literals} ({a}) ({b})))"
        );
        assert_eq!(
            vm.eval(&program).unwrap().values,
            [alloc::format!("(({a}) ({b}))")]
        );
        vm.try_collect_garbage().unwrap();
    }
}

#[test]
fn syntax_rules_duplicate_in_late_page_keeps_old_bindings() {
    let mut vm = crate::Vm::default();
    vm.eval("(define saved 41)").unwrap();
    let vars = (0..65)
        .rev()
        .map(|n| alloc::format!("v{n:03}"))
        .collect::<Vec<_>>()
        .join(" ");
    let program = alloc::format!("(let-syntax ((bad (syntax-rules () ((_ {vars} v064) #f)))) 1)");
    let err = vm.eval(&program).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Syntax);
    assert!(err.message.contains("Duplicate pattern variable"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(let-syntax ((m (syntax-rules () ((_ x ...) (+ x ...))))) (m saved 1))")
            .unwrap()
            .values,
        ["42"]
    );
}
