use crate::{
    Datum, Error, ErrorKind, Result, compiler,
    heap::{Object, Value},
    libraries::{self, Imports},
    primitives::Action,
    vm::{Vm, return_bundle},
};
use alloc::{vec, vec::Vec};

pub(crate) const NAMES: &[&str] = &[
    "environment",
    "eval",
    "null-environment",
    "scheme-report-environment",
];
const REPORT_SYNTAX: &str = "quote lambda if set! begin cond and or case let let* letrec do delay quasiquote else => unquote unquote-splicing define define-syntax let-syntax letrec-syntax syntax-rules ... _";
const REPORT_PROCEDURES: &str = "eqv? eq? equal? number? complex? real? rational? integer? exact? inexact? = < > <= >= zero? positive? negative? odd? even? max min + - * / abs quotient remainder modulo gcd lcm numerator denominator floor ceiling truncate round rationalize exp log sin cos tan asin acos atan sqrt expt make-rectangular make-polar real-part imag-part magnitude angle exact->inexact inexact->exact number->string string->number not boolean? pair? cons car cdr set-car! set-cdr! null? list? list length append reverse list-tail list-ref memq memv member assq assv assoc symbol? symbol->string string->symbol char? char=? char<? char>? char<=? char>=? char-ci=? char-ci<? char-ci>? char-ci<=? char-ci>=? char-alphabetic? char-numeric? char-whitespace? char-upper-case? char-lower-case? char->integer integer->char char-upcase char-downcase string? make-string string string-length string-ref string-set! string=? string-ci=? string<? string>? string<=? string>=? string-ci<? string-ci>? string-ci<=? string-ci>=? substring string-append string->list list->string string-copy string-fill! vector? make-vector vector vector-length vector-ref vector-set! vector->list list->vector vector-fill! procedure? apply map for-each force call-with-current-continuation values call-with-values dynamic-wind eval scheme-report-environment null-environment call-with-input-file call-with-output-file input-port? output-port? current-input-port current-output-port with-input-from-file with-output-to-file open-input-file open-output-file close-input-port close-output-port read read-char peek-char eof-object? write display newline write-char";
fn datum(vm: &mut Vm, v: &Value) -> Result<Datum> {
    vm.cancellation
        .check()
        .map_err(|error| error.with_span(vm.debug_event().source))?;
    vm.export_eval(v)
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use alloc::collections::BTreeSet;
    #[test]
    fn report_environment_keywords_match_exact_r6rs_bindings_and_exclusions() {
        let mut vm = Vm::default();
        let mut environment = |name: &str| {
            let version = vm.num(crate::Number::integer(5)).unwrap();
            let Action::Return(values) = call(&mut vm, name, vec![version]).unwrap() else {
                panic!("expected environment");
            };
            let Object::EvaluationEnvironment(bindings) = vm.heap.get(&values[0]).unwrap() else {
                panic!("expected environment object");
            };
            bindings.clone()
        };
        let syntax = environment("null-environment");
        let report = environment("scheme-report-environment");
        let expected: BTreeSet<_> = [
            "quote",
            "lambda",
            "if",
            "set!",
            "begin",
            "cond",
            "and",
            "or",
            "case",
            "let",
            "let*",
            "letrec",
            "do",
            "delay",
            "quasiquote",
            "else",
            "=>",
            "unquote",
            "unquote-splicing",
            "define",
            "define-syntax",
            "let-syntax",
            "letrec-syntax",
            "syntax-rules",
            "...",
            "_",
        ]
        .into_iter()
        .collect();
        assert_eq!(
            syntax
                .keys()
                .map(|name| name.as_str())
                .collect::<BTreeSet<_>>(),
            expected
        );
        for (name, binding) in syntax.iter() {
            assert_eq!(report.get(name), Some(binding), "{name}");
        }
        let base = libraries::import_set(
            &Datum::list(vec![Datum::symbol("rnrs"), Datum::symbol("base")]),
            0,
            &crate::Cancellation::try_new().unwrap(),
        )
        .unwrap();
        for name in ["else", "=>", "...", "_"] {
            // Phase availability belongs to the import context, not binding identity.
            let identity =
                |binding: &crate::libraries::Binding| (binding.canonical.clone(), binding.syntax);
            assert_eq!(
                base.get(name).map(identity),
                syntax.get(name).map(identity),
                "{name}"
            );
        }
        for name in [
            "load",
            "interaction-environment",
            "transcript-on",
            "transcript-off",
            "char-ready?",
            "raise",
            "environment",
            "letrec*",
            "syntax-case",
            "call/cc",
        ] {
            assert!(!report.contains_key(name), "{name}");
        }
    }
    #[test]
    fn dynamic_datum_conversion_observes_cancellation_and_preserves_context_span() {
        let mut vm = Vm::default();
        vm.start_named("eval.ss", "1").unwrap();
        let span = vm.debug_event().source;
        vm.cancellation.cancel();
        let failure = datum(&mut vm, &Value::Nil).unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Cancelled);
        assert_eq!(*failure.span.unwrap(), span);
    }
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
    if name == "environment" {
        let mut specs = Vec::new();
        let mut pending = Datum::Unspecified;
        let outcome = (|| {
            for arg in args {
                pending = datum(vm, arg)?;
                specs.try_reserve(1).map_err(|_| {
                    Error::allocation_failed("Cannot retain environment import specifications")
                })?;
                specs.push(core::mem::replace(&mut pending, Datum::Unspecified));
            }
            if let Some(imports) = vm.realm.initialized_environment(&specs, vm)? {
                return environment_result(vm, imports);
            }
            let mut expansion = vm.expansion.take_for_compilation();
            let limits = vm.limits.clone();
            let realm = vm.realm.clone();
            let program = compiler::compile_environment(
                core::mem::take(&mut specs),
                &limits,
                realm,
                &mut expansion,
                Some(vm),
            );
            vm.expansion = expansion;
            let program = program.map_err(|mut e| {
                if e.kind == ErrorKind::Library {
                    // Runtime import specifications originate at the call to environment.
                    e.span = None;
                    e.offset = None;
                    return e;
                }
                if matches!(
                    e.kind,
                    ErrorKind::Resource
                        | ErrorKind::Restriction
                        | ErrorKind::Cancelled
                        | ErrorKind::Fatal
                        | ErrorKind::Verify
                ) {
                    e
                } else {
                    let mut failure = Error::from_message(ErrorKind::Assertion, e.message);
                    failure.diagnostic_allocation_failed = e.diagnostic_allocation_failed;
                    failure
                }
            })?;
            compiled_environment_result(vm, program)
        })();
        vm.retire_evaluation_input(Datum::Vector(specs));
        vm.retire_evaluation_input(pending);
        return outcome;
    }
    if !vm.security.allow_dynamic_eval {
        return Err(crate::security::security_error(
            "security:eval-denied: dynamic eval/environment is disabled by security policy",
        ));
    }
    let count = if name == "eval" { 2 } else { 1 };
    if args.len() != count {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Evaluation argument count mismatch",
        ));
    }
    if name != "eval" {
        if vm.number(&args[0])?.as_integer()? != 5.into() {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Report environment version must be exactly five",
            ));
        }
        return report_environment(vm, name == "null-environment");
    }

    let imports = match vm.heap.get_optional(&args[1]) {
        Some(Object::EvaluationEnvironment(imports)) => imports.clone(),
        _ => {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Expected eval environment",
            ));
        }
    };
    let mut expression = Datum::Unspecified;
    let program = datum(vm, &args[0]).and_then(|input| {
        expression = input;
        let mut expansion = vm.expansion.take_for_compilation();
        let limits = vm.limits.clone();
        let realm = vm.realm.clone();
        let compiled = compiler::compile_expression(
            &expression,
            &limits,
            imports,
            realm,
            &mut expansion,
            Some(vm),
        );
        vm.expansion = expansion;
        compiled
    });
    vm.retire_evaluation_input(expression);
    let program = match program {
        Ok(program) => program,
        Err(e)
            if e.condition.is_none()
                && matches!(e.kind, ErrorKind::Compile | ErrorKind::Syntax) =>
        {
            let chars = vm.condition_error_text(e)?;
            let message = vm.heap.alloc(Object::String(chars, false))?;
            let message = vm.condition("&message", return_bundle([message])?)?;
            let syntax = vm.condition(
                "&syntax",
                return_bundle([args[0].clone(), Value::Boolean(false)])?,
            )?;
            let failure = vm.compound_condition(return_bundle([syntax, message])?)?;
            return Ok(Action::RaiseCoded(failure, ErrorKind::Syntax));
        }
        Err(e) => return Err(e),
    };
    // 活跃帧、闭包和续延由代码 GC 跟踪。会话只累计新安装的库及外层提交。
    let function = vm.retain_program(program, false)?;
    let env = vm.heap.alloc(Object::Env {
        parent: None,
        bindings: Default::default(),
    })?;
    let closure = vm.heap.alloc(Object::Closure { function, env })?;
    Ok(Action::Apply(closure, vec![]))
}

// Code installation and the three heap objects keep their existing staged
// commit semantics. Retain imports independently until environment publication.
pub(crate) fn compiled_environment_result(
    vm: &mut Vm,
    mut program: compiler::Program,
) -> Result<Action> {
    let mut pending_imports = program.imports.take();
    let outcome = (|| {
        if pending_imports.is_none() {
            pending_imports = Some(libraries::share_imports(Imports::new())?);
        }
        let function = vm.retain_program(program, false)?;
        let mut result = return_bundle([Value::Unspecified])?;
        let mut object = Object::EvaluationEnvironment(pending_imports.take().unwrap());
        let published = vm.heap.alloc_retained(&mut object);
        if let Object::EvaluationEnvironment(imports) = object {
            pending_imports = Some(imports);
        }
        let environment = published?;
        let env = vm.heap.alloc(Object::Env {
            parent: None,
            bindings: Default::default(),
        })?;
        let closure = vm.heap.alloc(Object::Closure { function, env })?;
        result[0] = environment;
        Ok(Action::Initialize(closure, result))
    })();
    if let Some(imports) = pending_imports {
        vm.retire_evaluation_imports(imports);
    }
    outcome
}

// Shared publication boundary for cached and report environments.
pub(crate) fn environment_result(vm: &mut Vm, imports: libraries::SharedImports) -> Result<Action> {
    let mut object = Object::EvaluationEnvironment(imports);
    let outcome = (|| {
        let mut result = return_bundle([Value::Unspecified])?;
        result[0] = vm.heap.alloc_retained(&mut object)?;
        Ok(Action::Return(result))
    })();
    if let Object::EvaluationEnvironment(imports) = object {
        vm.retire_evaluation_imports(imports);
    }
    outcome
}

fn report_environment(vm: &mut Vm, syntax_only: bool) -> Result<Action> {
    let mut all = Imports::new();
    let mut staged = Imports::new();
    let mut entries = Imports::new().into_iter();
    let outcome = (|| {
        if vm.realm.library_set.is_full() {
            for names in [
                &["rnrs"][..],
                &["rnrs", "r5rs"],
                &["rnrs", "eval"],
                &["rnrs", "mutable-pairs"],
                &["rnrs", "mutable-strings"],
            ] {
                vm.cancellation.check()?;
                libraries::standard_imports_into(names, None, &vm.realm.library_set, &mut staged)?;
                if all.is_empty() {
                    all = core::mem::take(&mut staged);
                } else {
                    entries = core::mem::take(&mut staged).into_iter();
                    for (name, binding) in entries.by_ref() {
                        all.try_insert(name, binding)?;
                    }
                }
            }
        } else {
            vm.realm.library_set.implicit_imports_retained(
                &vm.cancellation,
                &mut all,
                &mut staged,
                &mut entries,
            )?;
        }
        all.retain(|name, _| {
            REPORT_SYNTAX.split_whitespace().any(|n| n == name)
                || !syntax_only
                    && (REPORT_PROCEDURES.split_whitespace().any(|n| n == name)
                        || name.starts_with('c')
                            && name.ends_with('r')
                            && (4..=6).contains(&name.len())
                            && name[1..name.len() - 1]
                                .chars()
                                .all(|c| matches!(c, 'a' | 'd')))
        });
        let imports = libraries::share_imports_retained(&mut all)?;
        environment_result(vm, imports)
    })();
    // At a failure either staged or entries owns the second partial table.
    // After sharing, all is empty and the result helper owns the rejected Arc.
    vm.retire_evaluation_entries(entries);
    vm.retire_evaluation_table(staged);
    vm.retire_evaluation_table(all);
    outcome
}
