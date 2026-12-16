use super::*;
use alloc::format;
use num_bigint::BigInt;

pub(super) fn compiler<'a>(limits: &'a Limits, expansion: &'a mut Expansion) -> Compiler<'a> {
    Compiler {
        interactive: false,
        transformer_input: None,
        location: None,
        epoch: 1,
        functions: vec![Function::default()],
        scopes: Vec::new(),
        locals_function: None,
        limits,
        count: 0,
        recursion: 0,
        nesting: 0,
        identifiers: OrderedBindings::default(),
        introductions: OrderedBindings::default(),
        introduction_contexts: crate::name_table::NameTable::new(),
        fresh: 0,
        expansion_work: 0,
        macro_expansions: 0,
        binding_uses: Vec::new(),
        record_scopes: vec![RecordScope::default()],
        imports: None,
        globals: SharedNames::default(),
        global_slots: BTreeMap::new(),
        namespace: None,
        realm: Realm::default(),
        loading: BTreeSet::new(),
        macro_scopes: vec![SyntaxScope::default()],
        macros: Default::default(),
        pattern_scopes: Vec::new(),
        expansion,
        transformer_depth: 0,
        initializers: BTreeMap::new(),
        executor: None,
        reentrant: false,
    }
}

fn imports(libraries: &str, specs: &str) -> crate::libraries::SharedImports {
    let limits = Limits::default();
    let source = format!("{libraries}(import {specs}) 0");
    let mut expansion = Expansion::default();
    expansion.locations = crate::DatumReader::new("test.ss", &source, limits.clone())
        .unwrap()
        .read_all()
        .unwrap();
    compile_libraries(&limits, &[], &mut expansion, &[])
        .unwrap()
        .imports
        .unwrap()
}

#[test]
fn runtime_conversion_preserves_a_dotted_list_tail() {
    let datum = Datum::List(
        vec![Datum::Boolean(true, None)],
        Some(Box::new(Datum::Symbol("tail".into(), None))),
        None,
    );
    assert_eq!(
        datum.runtime().unwrap(),
        crate::Datum::List(
            vec![crate::Datum::Boolean(true)],
            Some(Box::new(crate::Datum::Symbol("tail".into()))),
        )
    );
}

#[test]
fn emit_wide_scope_can_cancel_registration_and_retry() {
    let limits = Limits::default();
    let mut expansion = Expansion::default();
    let mut c = compiler(&limits, &mut expansion);
    c.push_scope((0..512).map(|i| format!("v{i}"))).unwrap();
    let slot = c.slot("v511");
    c.expansion.cancellation = crate::Cancellation::after_polls(4).0;
    assert_eq!(
        c.emit(0, Op::Load(slot.clone())).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(c.functions[0].code.is_empty());
    assert!(c.functions[0].locations.is_empty());
    assert!(c.functions[0].lexical_depths.is_empty());
    assert!((1..512).contains(&c.functions[0].locals.len()));
    assert_eq!(c.count, 0);
    c.expansion.cancellation = crate::Cancellation::default();
    assert_eq!(c.emit(0, Op::Load(slot.clone())).unwrap(), 0);
    assert_eq!(c.functions[0].locals.len(), 512);
    assert_eq!(c.functions[0].locals.get(&slot).unwrap(), "v511");
    assert_eq!(c.functions[0].lexical_depths, [Some(0)]);
}

#[test]
fn emit_locals_survive_shadowing_function_switches_and_internal_definitions() {
    let limits = Limits::default();
    let mut expansion = Expansion::default();
    let mut c = compiler(&limits, &mut expansion);
    c.push_scope([String::from("x")]).unwrap();
    let outer = c.slot("x");
    c.emit(0, Op::Load(outer.clone())).unwrap();
    c.functions.push(Function::default());
    c.push_scope([String::from("x")]).unwrap();
    let inner = c.slot("x");
    assert_ne!(inner, outer);
    c.emit(1, Op::Load(outer.clone())).unwrap();
    c.emit(1, Op::Set(inner.clone())).unwrap();
    let mut body = BodyExpansion {
        scope_depth: c.macro_scopes.len(),
        forms: Vec::new(),
        declared: crate::name_table::NameTable::new(),
        definitions: crate::name_table::NameTable::new(),
        syntax_definitions: crate::name_table::NameTable::new(),
        expression: false,
        local: true,
    };
    c.reserve_name(String::from("later"), &mut body).unwrap();
    let later = c.slot("later");
    c.emit(1, Op::Load(later.clone())).unwrap();
    c.emit(0, Op::Load(inner.clone())).unwrap();
    c.pop_scope();
    c.emit(0, Op::Set(outer.clone())).unwrap();
    c.emit(0, Op::Load(inner.clone())).unwrap();
    assert_eq!(
        c.functions[0].lexical_depths,
        [Some(0), Some(0), Some(0), None]
    );
    assert_eq!(c.functions[1].lexical_depths, [Some(1), Some(0), Some(0)]);
    for function in &c.functions {
        assert_eq!(function.locals.get(&outer).unwrap(), "x");
        assert_eq!(function.locals.get(&inner).unwrap(), "x");
        assert_eq!(function.locals.get(&later).unwrap(), "later");
        assert_eq!(function.code.len(), function.locations.len());
        assert_eq!(function.code.len(), function.lexical_depths.len());
    }
}

#[test]
fn emit_wide_submission_preserves_interaction_binding_across_retry() {
    use core::fmt::Write;

    let mut source = String::from("(begin (set! kept 0) (let (");
    for i in 0..128 {
        write!(source, "(x{i} {i})").unwrap();
    }
    source.push_str(") (set! kept x127) kept))");
    let mut vm = crate::Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 41)").unwrap();
    vm.set_cancellation(crate::Cancellation::after_polls(64).0)
        .unwrap();
    assert_eq!(
        vm.start_named("wide.ss", &source).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(!vm.is_running());
    vm.set_cancellation(crate::Cancellation::default()).unwrap();
    assert_eq!(vm.eval("kept").unwrap().values, ["41"]);
    assert_eq!(vm.eval(&source).unwrap().values, ["127"]);
    assert_eq!(vm.eval("kept").unwrap().values, ["127"]);
}

fn levels(numbers: &[i64]) -> Vec<BigInt> {
    let mut levels: Vec<_> = numbers.iter().copied().map(BigInt::from).collect();
    levels.sort();
    levels
}

#[test]
fn macro_ellipsis_scan_cancels_inside_the_run_and_preserves_escape_boundaries() {
    use core::cell::Cell;

    let limits = Limits::default();
    let mut expansion = Expansion::default();
    let c = compiler(&limits, &mut expansion);
    let mut input = vec![Datum::symbol("dots"); 257];
    input[201] = Datum::symbol("stop");
    let visited = Cell::new(0);
    let marker = |d: &Datum| {
        visited.set(visited.get() + 1);
        d.as_symbol() == Some("dots")
    };
    c.expansion.cancellation = crate::Cancellation::after_polls(2).0;
    assert_eq!(
        c.template_repetitions(&input, false, marker)
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
    assert_eq!(visited.get(), 128);
    c.expansion.cancellation = crate::Cancellation::default();
    assert_eq!(c.template_repetitions(&input, true, marker).unwrap(), 0);
    assert_eq!(visited.get(), 128);
    assert_eq!(c.template_repetitions(&input, false, marker).unwrap(), 201);
    assert_eq!(visited.get(), 330);
}

#[test]
fn macro_driver_search_can_cancel_before_the_dotted_tail_and_retry() {
    use crate::syntax::Template;

    let leaf = Template::Variable {
        index: 0,
        axes: 0..1,
    };
    let tail = Template::Variable {
        index: 1,
        axes: 0..3,
    };
    let vector = Template::Vector(vec![(leaf, 0); 512], None);
    let pattern = Template::List(vec![(vector, 0)], Some(Box::new(tail)), None);
    let token = crate::Cancellation::after_polls(129).0;
    assert_eq!(
        pattern.drives(2, &token).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    let live = crate::Cancellation::default();
    for depth in 0..=3 {
        assert_eq!(pattern.drives(depth, &live).unwrap(), depth < 3);
    }
}

#[test]
fn macro_repetition_error_preserves_the_previous_interaction_transformer() {
    let mut vm = crate::Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define-syntax flatten (syntax-rules () ((_ ((x ...) ...)) '(x ... ...))))")
        .unwrap();
    let error = vm
        .eval("(let-syntax ((bad (syntax-rules () ((_ (x ...)) '(x ... ...))))) (bad (1)))")
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Syntax);
    assert!(error.message.contains("enough dimensions"));
    assert_eq!(
        vm.eval("(flatten ((1 2) () (3)))").unwrap().values,
        ["(1 2 3)"]
    );
    assert_eq!(
        vm.eval("(syntax-case #'((1 2) () (3)) () (((x ...) ...) (syntax->datum #'(x ... ...))))")
            .unwrap()
            .values,
        ["(1 2 3)"]
    );
}
#[test]
fn standard_alias_phase_sets_preserve_binding_identity() {
    let scope = imports(
        "",
        "(rnrs base) (prefix (only (rnrs) +) all:) (for (rename (only (rnrs base) +) (+ sum)) expand (meta -3)) (only (rnrs) +)",
    );
    assert_eq!(scope["+"].phases.as_slice(), levels(&[0, 1]));
    assert_eq!(scope["all:+"].phases.as_slice(), levels(&[0, 1]));
    assert_eq!(scope["sum"].phases.as_slice(), levels(&[1, -3]));
    assert_eq!(scope["syntax-rules"].phases.as_slice(), levels(&[1]));
    assert_eq!(scope["set!"].phases.as_slice(), levels(&[0, 1]));
    assert_eq!(scope["+"].canonical, scope["sum"].canonical);
    assert_eq!(scope["sum"].canonical, scope["all:+"].canonical);
}
#[test]
fn reexports_add_huge_exact_integer_phase_levels() {
    let libraries = "(library (source) (export n) (import (rnrs)) (define n 7)) (library (relay) (export (rename (x public))) (import (for (rename (only (source) n) (n x)) (meta -2) expand))) ";
    let huge: BigInt = "999999999999999999999999999999".parse().unwrap();
    let scope = imports(
        libraries,
        &format!("(for (prefix (except (relay)) p:) (meta 3) (meta {huge}))"),
    );
    assert_eq!(
        scope["p:public"].phases.as_slice(),
        [1.into(), 4.into(), &huge - 2, &huge + 1]
    );
}
#[test]
fn empty_import_levels_keep_bindings_with_empty_phase_sets() {
    assert!(
        imports("", "(for (rnrs))")["+"]
            .phases
            .as_slice()
            .is_empty()
    );
}

#[test]
fn import_runtime_phase_check_rejects_malformed_wrappers_without_panicking() {
    for source in ["(for)", "(for (rnrs) (meta))", "(for (rnrs) (meta 0 1))"] {
        let forms = crate::read(source, &Limits::default()).unwrap();
        assert_eq!(
            crate::libraries::runs(&forms[0]).unwrap_err().kind,
            ErrorKind::Library
        );
    }
}

#[test]
fn repeated_reexports_union_levels_without_changing_canonical_identity() {
    let scope = imports(
        "(library (repeat) (export (rename (a value) (b value))) (import (for (rename (only (rnrs base) +) (+ a)) (meta -2)) (for (rename (only (rnrs base) +) (+ b)) expand))) ",
        "(rnrs base) (repeat)",
    );
    assert_eq!(scope["value"].phases.as_slice(), levels(&[-2, 1]));
    assert_eq!(scope["value"].canonical, scope["+"].canonical);
}

#[test]
fn nested_reexports_retain_all_eight_phase_sums_and_original_binding() {
    let huge: BigInt = "999999999999999999999999999999".parse().unwrap();
    let scope = imports(
        "(library (source) (export n) (import (rnrs)) (define n 42)) (library (first) (export n) (import (for (source) (meta -2) expand))) (library (second) (export n) (import (for (first) (meta 3) (meta 7)))) ",
        &format!("(source) (for (prefix (second) p:) (meta -10) (meta {huge}))"),
    );
    let mut expected = levels(&[-9, -6, -5, -2]);
    expected.extend([&huge + 1, &huge + 4, &huge + 5, &huge + 8]);
    assert_eq!(scope["p:n"].phases.as_slice(), expected);
    assert_eq!(scope["n"].canonical, scope["p:n"].canonical);
}

#[test]
fn binding_keys_ignore_resolution_but_retain_every_introduction_component() {
    let raw = Datum::symbol("x");
    let identifier = |key: &str, name: &str, binding| {
        Datum::Identifier(Box::new(Identifier {
            source: None,
            name: name.into(),
            key: key.into(),
            binding,
            reference: None,
            definition: None,
        }))
    };
    let scoped = identifier("x", "x", IdentifierBinding::Runtime("slot-1".into()));
    assert_ne!(
        IdentifierBinding::Unbound("x".into()),
        IdentifierBinding::Runtime("slot-1".into())
    );
    assert_eq!(raw.as_symbol(), scoped.as_symbol());
    let marked_a = identifier("mark-1/x", "x", IdentifierBinding::Unbound("x".into()));
    let marked_b = identifier("mark-1/x", "x", IdentifierBinding::Runtime("slot-1".into()));
    assert_ne!(format!("{marked_a:?}"), format!("{marked_b:?}"));
    assert_eq!(marked_a.as_symbol(), marked_b.as_symbol());
    assert_ne!(
        marked_a.as_symbol(),
        identifier("mark-2/x", "x", IdentifierBinding::Unbound("x".into())).as_symbol()
    );
    assert_ne!(
        marked_a.as_symbol(),
        identifier("mark-1/y", "y", IdentifierBinding::Unbound("y".into())).as_symbol()
    );
    assert_ne!(
        marked_a.as_symbol(),
        identifier(
            "mark-1/mark-1/x",
            "x",
            IdentifierBinding::Unbound("x".into())
        )
        .as_symbol()
    );
}

#[test]
fn compiled_program_and_later_compilation_retain_cancellation() {
    let token = crate::Cancellation::default();
    let mut expansion = Expansion::default();
    expansion.cancellation = token.clone();
    let limits = Limits::default();
    expansion.locations = crate::DatumReader::new("test.ss", "(import (rnrs)) 42", limits.clone())
        .unwrap()
        .read_all()
        .unwrap();
    let program = compile_libraries(&limits, &[], &mut expansion, &[]).unwrap();
    token.cancel();
    assert_eq!(program.verify().unwrap_err().kind, ErrorKind::Cancelled);
    expansion.locations = crate::DatumReader::new("test.ss", "(+ 1 2)", limits.clone())
        .unwrap()
        .read_all()
        .unwrap();
    assert_eq!(
        compile_libraries(&limits, &[], &mut expansion, &[])
            .err()
            .unwrap()
            .kind,
        ErrorKind::Cancelled
    );
}

#[test]
fn retained_syntax_rules_poll_the_defining_cancellation_before_matching() {
    let limits = Limits::default();
    let mut expansion = Expansion::default();
    let token = expansion.cancellation.clone();
    let mut compiler = compiler(&limits, &mut expansion);
    let source = crate::read("(syntax-rules () ((_ x ...) (list x ...)))", &limits).unwrap();
    let rules =
        syntax_rules::Transformer::parse(&mut compiler, &Datum::from_runtime(&source[0]).unwrap())
            .unwrap();
    let input = crate::read("(m 1 2)", &limits).unwrap();
    token.cancel();
    assert_eq!(
        rules
            .expand(&mut compiler, &Datum::from_runtime(&input[0]).unwrap())
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
}

#[test]
fn library_resolution_limits_recover_without_committing_failed_imports() {
    let mut vm = crate::Vm::default();
    let imports = "(empty) ".repeat(10001);
    let error = vm
        .eval(&alloc::format!(
            "(library (empty) (export) (import)) (import {imports}) 99"
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Restriction);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    assert_eq!(
        vm.eval("(library (empty) (export) (import)) (import (empty)) 42")
            .unwrap()
            .values,
        ["42"]
    );

    let declarations = (0..1025)
        .map(|index| alloc::format!("(library (declared l{index}) (export) (import)) "))
        .collect::<String>();
    let error = vm
        .eval(&alloc::format!("{declarations} (import) 99"))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Library);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn wide_input_preflight_yields_before_publishing_an_expansion_epoch() {
    use core::{
        future::Future,
        num::NonZeroUsize,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    let forms = [RuntimeDatum::list(vec![
        RuntimeDatum::symbol("quote"),
        RuntimeDatum::Vector(vec![RuntimeDatum::Boolean(true); 4096]),
    ])];
    let limits = Limits::default();
    let budget = crate::resources::ResourceBudget::new(Default::default()).unwrap();
    let mut expansion = Expansion::default();
    expansion.epoch = 14;
    expansion.budget = Some(budget);
    let cancel = expansion.cancellation.clone();
    {
        let mut future = pin!(compile_with_imports_sliced(
            &forms,
            &limits,
            None,
            (CompileMode::Expression, NonZeroUsize::new(8).unwrap()),
            Realm::default(),
            &mut expansion,
            None,
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        cancel.cancel();
        assert!(
            matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
        );
    }
    assert_eq!(expansion.epoch, 14);
    expansion.cancellation = crate::Cancellation::default();
    let result = compile_with_imports(
        &forms,
        &limits,
        None,
        CompileMode::Expression,
        Realm::default(),
        &mut expansion,
        None,
    );
    assert!(result.is_ok(), "{:?}", result.err());
    assert_eq!(expansion.epoch, 15);
}

#[test]
fn identifier_walk_yields_and_preserves_vector_and_dotted_names_on_retry() {
    use core::{
        future::Future,
        num::NonZeroUsize,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    let forms = [RuntimeDatum::List(
        vec![RuntimeDatum::Vector(vec![
            RuntimeDatum::symbol("head");
            128
        ])],
        Some(Box::new(RuntimeDatum::symbol("tail"))),
    )];
    let expansion = Expansion::default();
    let width = NonZeroUsize::new(8).unwrap();
    let mut names = OrderedBindings::default();
    {
        let mut future = pin!(collect_identifiers_sliced(
            &forms, &mut names, &expansion, width
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        expansion.cancellation.cancel();
        assert!(
            matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
        );
    }
    assert!(names.get("head").is_some());
    assert!(names.get("tail").is_none());
    expansion.cancellation.reset_owned();
    crate::arithmetic_slice::finish(collect_identifiers_sliced(
        &forms, &mut names, &expansion, width,
    ))
    .unwrap();
    assert_eq!(
        names
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["head", "tail"]
    );
}

#[test]
fn frozen_scan_yields_and_checks_a_late_assignment_after_retry() {
    use core::{
        future::Future,
        num::NonZeroUsize,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    let limits = Limits::default();
    let mut expansion = Expansion::default();
    let mut c = compiler(&limits, &mut expansion);
    c.realm.freeze_name("protected", c.expansion).unwrap();
    c.functions[0].code = vec![Op::Pop; 128].into();
    c.functions.push(Function {
        code: vec![Op::Set("protected".into())].into(),
        ..Function::default()
    });
    let width = NonZeroUsize::new(8).unwrap();
    {
        let mut future = pin!(c.validate_frozen(width));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        c.expansion.cancellation.cancel();
        assert!(
            matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
        );
    }
    c.expansion.cancellation.reset_owned();
    for steps in [width, NonZeroUsize::MAX] {
        let error = crate::arithmetic_slice::finish(c.validate_frozen(steps)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Compile);
        assert_eq!(
            error.message.as_str(),
            "Cannot assign exported library binding"
        );
    }
    c.functions[1].code = vec![Op::Set("local".into())].into();
    crate::arithmetic_slice::finish(c.validate_frozen(width)).unwrap();
}

#[test]
fn dynamic_compilation_shares_the_environment_import_table() {
    let spec = RuntimeDatum::list(vec![
        RuntimeDatum::symbol("rnrs"),
        RuntimeDatum::symbol("base"),
    ]);
    let imports = crate::libraries::share_imports(
        crate::libraries::import_set(&spec, 0, &crate::Cancellation::try_new().unwrap()).unwrap(),
    )
    .unwrap();
    let original_len = imports.len();
    let mut expansion = Expansion::default();
    for value in [1, 42] {
        let form = RuntimeDatum::Number(crate::Number::integer(value));
        let program = compile_expression(
            &form,
            &Limits::default(),
            imports.clone(),
            Realm::default(),
            &mut expansion,
            None,
        )
        .unwrap();
        assert!(triomphe::Arc::ptr_eq(
            &imports,
            program.imports.as_ref().unwrap()
        ));
    }
    assert_eq!(imports.len(), original_len);
    assert_eq!(triomphe::Arc::strong_count(&imports), 1);
}
