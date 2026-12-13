use crate::{ErrorKind, RunState, Vm};
use alloc::{format, string::ToString};

fn enter(vm: &mut Vm, source: &str, name: &str) {
    vm.start(source).unwrap();
    for _ in 0..4096 {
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
    panic!("{name} completed without a scheduling boundary");
}

fn reference(text: &str) -> u32 {
    text.encode_utf16().fold(0u32, |acc, unit| {
        acc.wrapping_mul(31).wrapping_add(u32::from(unit))
    })
}

#[test]
fn text_hash_retains_input_across_slices_and_matches_utf16_reference() {
    let text = "ß𐐀İ😀ﬃ".repeat(90);
    let folded = "ss𐐨i\u{307}😀ffi".repeat(90);
    for name in ["string-hash", "string-ci-hash", "symbol-hash"] {
        let mut vm = Vm::default();
        let source = if name == "symbol-hash" {
            format!("({name} (string->symbol \"{text}\"))")
        } else {
            format!("({name} (string-copy \"{text}\"))")
        };
        enter(&mut vm, &source, name);
        for _ in 0..3 {
            vm.try_collect_garbage().unwrap();
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert!(vm.native_work.as_ref().is_some_and(|w| w.name() == name));
        }
        let RunState::Complete(result) = vm.run_language_slice_for_test(128).unwrap() else {
            panic!("hash did not finish")
        };
        assert_eq!(
            result.values,
            [reference(if name == "string-ci-hash" {
                &folded
            } else {
                &text
            })
            .to_string()]
        );
    }
}

#[test]
fn text_hash_cancel_leaves_binding_available_for_retry() {
    let mut vm = Vm::default();
    vm.eval(r"(define result 'old) (define input (make-string 513 #\x00df))")
        .unwrap();
    enter(
        &mut vm,
        "(set! result (string-ci-hash input))",
        "string-ci-hash",
    );
    vm.cancel();
    assert_eq!(
        vm.run_language_slice_for_test(1).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("result").unwrap().values, ["old"]);
    assert_eq!(
        vm.eval("(string-ci-hash input)").unwrap().values,
        [reference(&"ss".repeat(513)).to_string()]
    );
}

#[test]
fn text_hash_fold_cost_counts_expansion_and_utf16_pairs() {
    use crate::{ResourceLimits, heap::Object, resources::ResourceBudget};
    use alloc::vec;
    let mut vm = Vm::default();
    let s = vm
        .heap
        .alloc(Object::String(vec!['ß', '😀'], false))
        .unwrap();
    for (limit, success) in [(19, false), (20, true)] {
        let budget = ResourceBudget::new(ResourceLimits {
            work_units: limit,
            ..Default::default()
        })
        .unwrap();
        vm.attach_budget(Some(budget.clone()));
        let result = crate::primitives::call(&mut vm, "string-ci-hash", vec![s.clone()]);
        if success {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(e) if e.kind==ErrorKind::Resource));
        }
        assert_eq!(budget.usage().work_units, limit);
        vm.attach_budget(None);
    }
}
