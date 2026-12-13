use crate::{ErrorKind, RunState, Vm, heap::Value};
use triomphe::Arc;

fn reach(vm: &mut Vm, name: &str, target: usize) {
    let mut seen = 0;
    for _ in 0..20_000 {
        let instructions = vm.statistics().instructions;
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        if vm.statistics().instructions > instructions
            && vm.native_work.as_ref().is_some_and(|w| w.name() == name)
        {
            seen += 1;
            if seen == target {
                return;
            }
        }
    }
    panic!("did not reach {name} {target}");
}

#[test]
fn host_repeated_rewrites_preserve_buffer_ownership_gc_and_final_result_or_cancel() {
    for (name, expression, target, expected) in [
        ("list->vector", "(list->vector xs)", 96, "(#(#(42)) 0)"),
        ("append", "(append xs '())", 32, "((#(42)) 0)"),
        (
            "apply",
            "(apply capture 'fixed xs)",
            32,
            "((fixed #(42)) 1)",
        ),
    ] {
        for cancel in [false, true] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval(
                "(define xs (vector->list (make-vector 4096 'payload)))
                (define result 'old) (define calls 0)
                (define (capture . args) (set! calls (+ calls 1)) args)",
            )
            .unwrap();
            let head = vm.eval("xs").unwrap().objects.remove(0);
            let marker = vm.eval("(vector 42)").unwrap().objects.remove(0);
            let nil = vm.eval("'()").unwrap().objects.remove(0);
            let Value::Symbol(symbol) = vm
                .heap
                .pair_fields(&vm.roots.get(&head).unwrap())
                .unwrap()
                .0
                .clone()
            else {
                panic!("symbol input");
            };
            vm.try_collect_garbage().unwrap();
            let baseline = Arc::strong_count(&symbol);
            vm.start(&alloc::format!("(set! result {expression})"))
                .unwrap();
            reach(&mut vm, name, target);
            let before = Arc::strong_count(&symbol);
            assert!(
                before > baseline + 512,
                "{name}: count={before}, baseline={baseline}"
            );
            vm.set_pair_car(&head, &marker).unwrap();
            assert!(
                before - Arc::strong_count(&symbol) <= 1,
                "{name} eagerly released accumulated buffer"
            );
            let retained = Arc::strong_count(&symbol);
            vm.set_pair_car(&head, &marker).unwrap();
            vm.set_pair_cdr(&head, &nil).unwrap();
            assert_eq!(Arc::strong_count(&symbol), retained);
            drop(marker);
            drop(head);
            drop(nil);
            vm.try_collect_garbage().unwrap();
            if cancel {
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                vm.try_collect_garbage().unwrap();
                assert_eq!(vm.eval("(list result calls)").unwrap().values, ["(old 0)"]);
                vm.eval(&alloc::format!("(set! result {expression})"))
                    .unwrap();
            } else {
                for _ in 0..20_000 {
                    if let RunState::Complete(_) = vm.run_slice(1).unwrap() {
                        break;
                    }
                    vm.try_collect_garbage().unwrap();
                }
                assert!(!vm.is_running());
            }
            assert_eq!(vm.eval("(list result calls)").unwrap().values, [expected]);
            vm.eval("(set! xs '())").unwrap();
            vm.try_collect_garbage().unwrap();
            assert_eq!(Arc::strong_count(&symbol), 1);
        }
    }
}

#[test]
fn host_shrinking_list_after_reservation_does_not_publish_unused_large_capacity() {
    let mut vm = Vm::default();
    vm.eval("(define xs (vector->list (make-vector 4096 'x))) (define result #f)")
        .unwrap();
    let head = vm.eval("xs").unwrap().objects.remove(0);
    let nil = vm.eval("'()").unwrap().objects.remove(0);
    vm.start("(set! result (list->vector xs))").unwrap();
    // The validation pass has reserved output space, before the first copy page.
    reach(&mut vm, "list->vector", 64);
    vm.set_pair_cdr(&head, &nil).unwrap();
    for _ in 0..20_000 {
        if let RunState::Complete(_) = vm.run_slice(1).unwrap() {
            break;
        }
    }
    assert!(!vm.is_running());
    let root = vm.eval("result").unwrap().objects.remove(0);
    let crate::heap::Object::Vector(values, _) =
        vm.heap.get(&vm.roots.get(&root).unwrap()).unwrap()
    else {
        panic!("vector result");
    };
    assert_eq!(values.len(), 1);
    assert!(
        values.capacity() <= 64,
        "one-element result retained {} slots",
        values.capacity()
    );
}
