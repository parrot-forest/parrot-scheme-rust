use parrot_scheme_rust::{Engine, EngineConfig, Error, ErrorKind, SourceIdentity, expansion_trace};
fn failure(source: &str) -> Error {
    Engine::default()
        .evaluate_named("client.ss", source)
        .unwrap_err()
}
fn trace(error: &Error) -> parrot_scheme_rust::ExpansionTrace {
    expansion_trace(error.span.as_ref().expect("source span"), 64).unwrap()
}
#[test]
fn nested_rules_retain_calls_definitions_and_original_location() {
    let text = "(import (rnrs))\n(define-syntax inner (syntax-rules () ((_ x) (car x))))\n(define-syntax outer (syntax-rules () ((_ x) (inner x))))\n(outer 1)";
    let error = failure(text);
    assert_eq!(
        error.span.as_ref().unwrap().text().unwrap(),
        Some("(car x)")
    );
    let events = trace(&error);
    let events = events.events();
    assert_eq!(
        events
            .iter()
            .map(|event| event.keyword.as_str())
            .collect::<Vec<_>>(),
        ["inner", "outer"]
    );
    assert_eq!(events[0].invocation.text().unwrap(), Some("(inner x)"));
    assert_eq!(events[1].invocation.text().unwrap(), Some("(outer 1)"));
    assert_eq!(
        events[0].definition.text().unwrap(),
        Some("(syntax-rules () ((_ x) (car x)))")
    );
    assert_eq!(
        events[1].invocation.source.as_deref(),
        Some(&SourceIdentity::text("client.ss", text))
    );
    assert!(error.span.as_ref().unwrap().origin.is_some());
    assert_eq!(
        expansion_trace(error.span.as_ref().unwrap(), 1)
            .unwrap()
            .len(),
        1
    );
    assert!(expansion_trace(error.span.as_ref().unwrap(), 0).is_err());
}
#[test]
fn syntax_and_compile_errors_include_failing_transformer() {
    let error = failure("(import (rnrs)) (define-syntax only (syntax-rules () ((_ x) x))) (only)");
    assert_eq!(error.kind, ErrorKind::Syntax);
    let events = trace(&error);
    assert_eq!(events.events()[0].keyword, "only");
    assert_eq!(
        events.events()[0].invocation.text().unwrap(),
        Some("(only)")
    );
    let cause = error
        .cause
        .as_ref()
        .unwrap()
        .downcast_ref::<Error>()
        .unwrap();
    assert_eq!(cause.message, error.message);
    let error =
        failure("(import (rnrs)) (define-syntax bad (syntax-rules () ((_) missing))) (bad)");
    assert_eq!(error.kind, ErrorKind::Compile);
    assert_eq!(trace(&error).events()[0].keyword, "bad");
    assert_eq!(
        error.span.as_ref().unwrap().text().unwrap(),
        Some("missing")
    );
}
#[test]
fn procedural_transformers_keep_template_calls_and_syntax_conditions() {
    let error = failure("(import (rnrs)) (define-syntax bad (lambda (stx) #'(car 1))) (bad)");
    assert_eq!(trace(&error).events()[0].keyword, "bad");
    assert_eq!(
        error.span.as_ref().unwrap().text().unwrap(),
        Some("(car 1)")
    );
    let error = failure(
        "(import (rnrs)) (define-syntax reject (lambda (stx) (syntax-violation 'reject \"invalid\" stx))) (reject)",
    );
    assert_eq!(trace(&error).events()[0].keyword, "reject");
    assert!(error.condition.is_some() || error.raised.is_some());
    assert!(error.message.contains("invalid"));
}
#[test]
fn identifier_references_and_assignment_use_syntax_binding_names() {
    let error = failure("(import (rnrs)) (define-syntax ref (identifier-syntax (car 1))) ref");
    assert_eq!(trace(&error).events()[0].keyword, "ref");
    assert_eq!(
        trace(&error).events()[0].invocation.text().unwrap(),
        Some("ref")
    );
    let error = failure(
        "(import (rnrs)) (define-syntax slot (identifier-syntax (id 1) ((set! id value) (car value)))) (set! slot 2)",
    );
    assert_eq!(trace(&error).events()[0].keyword, "slot");
    assert_eq!(
        trace(&error).events()[0].invocation.text().unwrap(),
        Some("(set! slot 2)")
    );
    let error = failure("(import (rnrs)) (define-syntax ref (identifier-syntax 1)) (set! ref 2)");
    assert_eq!(trace(&error).events()[0].keyword, "ref");
    assert_eq!(error.kind, ErrorKind::Compile);
}
#[test]
fn generated_transformer_definitions_keep_their_expansion_history() {
    let error = failure(
        "(import (rnrs)) (define-syntax make (syntax-rules () ((_ name) (define-syntax name (syntax-rules () ((_) (car 1))))))) (make generated) (generated)",
    );
    let events = trace(&error);
    let events = events.events();
    assert_eq!(
        events
            .iter()
            .map(|event| event.keyword.as_str())
            .collect::<Vec<_>>(),
        ["generated", "make"]
    );
    assert_eq!(
        events[1].invocation.text().unwrap(),
        Some("(make generated)")
    );
    assert!(events[0].definition.expansion.is_some());
}
#[test]
fn imported_macros_keep_use_site_and_original_library_revision() {
    let library = "(library (origin) (export fail) (import (rnrs)) (define-syntax fail (syntax-rules () ((_) (car 1)))))";
    let mut engine = Engine::new(EngineConfig {
        named_library_sources: vec![("origin.sls".into(), library.into())],
        ..Default::default()
    });
    let error = engine
        .evaluate_named("client.ss", "(import (rnrs) (origin)) (fail)")
        .unwrap_err();
    let events = trace(&error);
    let event = &events.events()[0];
    assert_eq!(event.invocation.name, "client.ss");
    assert_eq!(event.definition.name, "origin.sls");
    assert_eq!(event.definition.source.as_ref().unwrap().content(), library);
    assert_eq!(event.invocation.text().unwrap(), Some("(fail)"));
}
#[test]
fn failed_interaction_keeps_old_macro_revision_after_redefinition_and_recovers() {
    let first = "(define-syntax bad (syntax-rules () ((_) (car 1))))";
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    session.evaluate("same.ss", first).unwrap();
    session
        .evaluate("close.ss", "(define (old) (bad))")
        .unwrap();
    session
        .evaluate("same.ss", "(define-syntax bad (syntax-rules () ((_) 42)))")
        .unwrap();
    let error = session.evaluate("call.ss", "(old)").unwrap_err();
    let events = trace(&error);
    let event = &events.events()[0];
    assert_eq!(event.definition.source.as_ref().unwrap().content(), first);
    assert_eq!(event.invocation.name, "close.ss");
    assert_eq!(session.evaluate("call.ss", "(bad)").unwrap().values, ["42"]);
}
#[test]
fn plain_expressions_have_no_invented_history() {
    let error = failure("(car 1)");
    assert!(trace(&error).is_empty());
    let span = error.span.unwrap();
    assert!(span.expansion.is_none());
    assert!(span.origin.is_none());
}
#[test]
fn enumeration_macros_keep_declaration_and_failing_member_source() {
    let error =
        failure("(import (rnrs)) (define-enumeration color (red green) colors) (colors red blue)");
    let events = trace(&error);
    let event = &events.events()[0];
    assert_eq!(event.keyword, "colors");
    assert_eq!(
        event.definition.text().unwrap(),
        Some("(define-enumeration color (red green) colors)")
    );
    assert_eq!(error.span.as_ref().unwrap().text().unwrap(), Some("blue"));
}
#[test]
fn long_expansion_histories_are_iterative_and_respect_limits() {
    let error =
        failure("(import (rnrs)) (define-syntax again (syntax-rules () ((_) (again)))) (again)");
    assert_eq!(error.kind, ErrorKind::Restriction);
    let span = error.span.as_ref().unwrap();
    assert_eq!(expansion_trace(span, 64).unwrap().len(), 64);
    assert_eq!(expansion_trace(span, 4096).unwrap().len(), 4096);
    assert!(expansion_trace(span, 4097).is_err());
}

#[test]
fn expansion_trace_preserves_shared_paths_and_distinct_equal_events() {
    use parrot_scheme_rust::{SourceExpansion, SourceSpan};
    use std::sync::Arc;
    use triomphe::Arc as FallibleArc;

    let leaf = SourceSpan::synthetic("trace.ss", 0, 0, 1, 1);
    let event = Arc::new(SourceExpansion {
        keyword: "leaf".into(),
        invocation: leaf.clone(),
        definition: leaf.clone(),
    });
    let twin = Arc::new((*event).clone());
    let position = |expansion| SourceSpan {
        expansion: Some(expansion),
        ..leaf.clone()
    };
    let origin = FallibleArc::try_new(position(event.clone())).unwrap();
    let root_event = Arc::new(SourceExpansion {
        keyword: "root".into(),
        invocation: SourceSpan {
            origin: Some(origin.clone()),
            ..position(event.clone())
        },
        definition: position(twin.clone()),
    });
    let root = SourceSpan {
        origin: Some(origin),
        ..position(root_event.clone())
    };
    let expected = [root_event, event, twin];
    for limit in [1, 2, 3, 4096] {
        let trace = expansion_trace(&root, limit).unwrap();
        assert_eq!(trace.len(), limit.min(expected.len()));
        for (actual, expected) in trace.events().iter().zip(&expected) {
            assert!(Arc::ptr_eq(actual, expected));
        }
    }
}
