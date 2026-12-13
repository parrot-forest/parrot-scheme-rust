use crate::{ErrorKind, RunState, Vm};

#[test]
fn work_quota_spans_chunks_and_recovers_after_exhaustion() {
    use crate::{ResourceLimits, resources::ResourceBudget};
    for (name, input) in [
        ("vector->list", "(make-vector 129 42)"),
        ("string->list", "(make-string 129 #\\b)"),
        ("bytevector->u8-list", "(make-bytevector 129 31)"),
    ] {
        let mut vm = Vm::default();
        vm.eval("(define result #f)").unwrap();
        until_conversion(
            &mut vm,
            &alloc::format!("(set! result ({name} {input}))"),
            name,
        );
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                work_units: 100,
                ..ResourceLimits::default()
            })
            .unwrap(),
        ));
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        assert!(vm.resources().work_units >= 64);
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            ErrorKind::Resource
        );
        vm.attach_budget(None);
        assert_eq!(
            vm.eval("(list result (+ 40 2))").unwrap().values,
            ["(#f 42)"]
        );
    }
}

fn until_conversion(vm: &mut Vm, source: &str, name: &str) {
    vm.start(source).unwrap();
    for _ in 0..2000 {
        if vm
            .native_work
            .as_ref()
            .is_some_and(|work| work.name() == name)
        {
            return;
        }
        if !matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ) {
            break;
        }
    }
    panic!("{name} completed before it yielded");
}

#[test]
fn chunks_keep_the_source_and_partial_list_alive() {
    for (name, input, check, expected) in [
        (
            "vector->list",
            "(let ((v (make-vector 129 (list 7)))) (vector-set! v 0 'start) (vector-set! v 128 'end) v)",
            "(set-car! (cadr r) 42) (list (car r) (car (list-ref r 127)) (list-ref r 128) (length r))",
            "(start 42 end 129)",
        ),
        (
            "string->list",
            "(let ((s (make-string 129 #\\x1f642))) (string-set! s 0 #\\a) (string-set! s 128 #\\z) s)",
            "(list (char->integer (car r)) (char->integer (cadr r)) (char->integer (list-ref r 128)) (length r))",
            "(97 128578 122 129)",
        ),
        (
            "bytevector->u8-list",
            "(let ((b (make-bytevector 129 255))) (bytevector-u8-set! b 0 1) (bytevector-u8-set! b 128 2) b)",
            "(list (car r) (cadr r) (list-ref r 128) (length r))",
            "(1 255 2 129)",
        ),
    ] {
        let mut vm = Vm::default();
        let source = alloc::format!("(let ((r ({name} {input}))) {check})");
        until_conversion(&mut vm, &source, name);
        for slice in 1..=3 {
            vm.try_collect_garbage().unwrap();
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert_eq!(vm.native_work.is_some(), slice < 3);
        }
        loop {
            if let RunState::Complete(result) = vm.run_language_slice_for_test(100).unwrap() {
                assert_eq!(result.values, [expected]);
                break;
            }
        }
    }
}

#[test]
fn cancellation_discards_partial_conversions_without_publishing_them() {
    for (name, input) in [
        ("vector->list", "(make-vector 129 3)"),
        ("string->list", "(make-string 129 #\\a)"),
        ("bytevector->u8-list", "(make-bytevector 129 11)"),
    ] {
        let mut vm = Vm::default();
        vm.eval("(define result 'unchanged)").unwrap();
        let source = alloc::format!("(set! result ({name} {input}))");
        until_conversion(&mut vm, &source, name);
        vm.run_language_slice_for_test(1).unwrap();
        vm.cancel();
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["unchanged"]);
        vm.eval(&source).unwrap();
        assert_eq!(vm.eval("(length result)").unwrap().values, ["129"]);
    }
}

#[test]
fn small_conversions_keep_the_inline_path() {
    for (name, make) in [
        ("vector->list", "make-vector"),
        ("string->list", "make-string"),
        ("bytevector->u8-list", "make-bytevector"),
    ] {
        let mut vm = Vm::default();
        for len in [0, 1, 63, 64] {
            vm.start(&alloc::format!("(length ({name} ({make} {len})))"))
                .unwrap();
            loop {
                assert!(vm.native_work.is_none());
                if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
                    assert_eq!(result.values, [alloc::format!("{len}")]);
                    break;
                }
            }
        }
    }
}

#[test]
fn integer_field_lists_yield_keep_roots_and_preserve_endianness() {
    for (name, order, expected) in [
        ("bytevector->uint-list", "big", "(4660 65535 43981 65)"),
        ("bytevector->sint-list", "big", "(4660 -1 -21555 65)"),
        ("bytevector->uint-list", "little", "(13330 65535 52651 65)"),
        ("bytevector->sint-list", "little", "(13330 -1 -12885 65)"),
    ] {
        let mut vm = Vm::default();
        let program = alloc::format!(
            "(let* ((b (make-bytevector 130 255))
                    (_ (bytevector-u16-set! b 0 #x1234 'big))
                    (_end (bytevector-u16-set! b 128 #xabcd 'big))
                    (r ({name} b '{order} 2)))
               (list (car r) (cadr r) (list-ref r 64) (length r)))"
        );
        until_conversion(&mut vm, &program, name);
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        assert!(vm.native_work.is_some());
        vm.try_collect_garbage().unwrap();
        loop {
            if let RunState::Complete(result) = vm.run_language_slice_for_test(1).unwrap() {
                assert_eq!(result.values, [expected]);
                break;
            }
        }
    }
}

#[test]
fn integer_field_lists_cancel_wide_fields_and_reuse_vm() {
    for name in ["bytevector->uint-list", "bytevector->sint-list"] {
        let mut vm = Vm::default();
        vm.eval("(define result 'original)").unwrap();
        let program = alloc::format!("(set! result ({name} (make-bytevector 8192 0) 'big 1024))");
        until_conversion(&mut vm, &program, name);
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        assert!(vm.native_work.is_some());
        vm.cancel();
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["original"]);
        vm.eval(&program).unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["(0 0 0 0 0 0 0 0)"]);
    }
}

#[test]
fn simple_conditions_keeps_immutable_pairs_and_component_identity_at_each_width() {
    let mut vm = Vm::default();
    vm.eval("(define part (make-warning)) (define pieces #f)")
        .unwrap();
    for width in [0usize, 1, 63, 64, 65, 129, 255, 256, 257, 512, 513] {
        vm.eval(&alloc::format!(
            "(define input (apply condition (vector->list (make-vector {width} part))))"
        ))
        .unwrap();
        vm.start("(set! pieces (simple-conditions input))").unwrap();
        let mut pending_steps = 0;
        loop {
            pending_steps += usize::from(vm.native_work.is_some());
            if matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Complete(_)
            ) {
                break;
            }
        }
        assert_eq!(
            pending_steps,
            if width <= 256 { 0 } else { width.div_ceil(256) }
        );
        assert_eq!(
            vm.eval("(length pieces)").unwrap().values,
            [alloc::format!("{width}")]
        );
        if width > 0 {
            let index = width - 1;
            let check = alloc::format!(
                "(let ((end (list-tail pieces {index})))
                (and (eq? part (car pieces)) (eq? part (car end))
                     (guard (c (else #t)) (set-car! end #f) #f)
                     (guard (c (else #t)) (set-cdr! pieces '()) #f)
                     (= (length pieces) {width})))"
            );
            assert_eq!(vm.eval(&check).unwrap().values, ["#t"]);
        }
    }
}

#[test]
fn simple_conditions_slices_trace_roots_and_release_partial_lists_on_error() {
    use crate::{ResourceLimits, resources::ResourceBudget};
    let mut vm = Vm::default();
    vm.eval("(define saved 'old) (define (new-condition)
       (let ((first (make-message-condition \"first\")) (last (make-message-condition \"last\")))
         (apply condition first (append (vector->list (make-vector 511 (make-warning))) (list last)))))").unwrap();
    let program = "(set! saved (simple-conditions (new-condition)))";
    for cancel in [false, true] {
        until_conversion(&mut vm, program, "simple-conditions");
        if !cancel {
            vm.attach_budget(Some(
                ResourceBudget::new(ResourceLimits {
                    work_units: 300,
                    ..ResourceLimits::default()
                })
                .unwrap(),
            ));
        }
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        vm.try_collect_garbage().unwrap();
        if cancel {
            vm.cancel();
        }
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            if cancel {
                ErrorKind::Cancelled
            } else {
                ErrorKind::Resource
            }
        );
        vm.attach_budget(None);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
    }
    until_conversion(&mut vm, program, "simple-conditions");
    let mut steps = 0;
    while vm.native_work.is_some() {
        vm.try_collect_garbage().unwrap();
        assert!(matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ));
        steps += 1;
    }
    assert_eq!(steps, 3);
    while matches!(
        vm.run_language_slice_for_test(8).unwrap(),
        RunState::Yielded
    ) {}
    assert_eq!(vm.eval("(and (= (length saved) 513) (string=? (condition-message (car saved)) \"first\")
                    (warning? (list-ref saved 256)) (string=? (condition-message (list-ref saved 512)) \"last\"))").unwrap().values,["#t"]);
}
