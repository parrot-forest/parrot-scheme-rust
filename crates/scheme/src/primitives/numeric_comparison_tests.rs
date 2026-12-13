use crate::{ErrorKind, RunState, Vm};
use alloc::{format, string::String};

fn expression(name: &str, count: usize, operand: impl Fn(usize) -> String) -> String {
    let mut source = format!("({name}");
    for index in 0..count {
        source.push(' ');
        source.push_str(&operand(index));
    }
    source.push(')');
    source
}

fn enter(vm: &mut Vm, name: &str, source: &str) {
    vm.start(source).unwrap();
    for _ in 0..10_000 {
        if vm.native_work.as_ref().is_some_and(|w| w.name() == name) {
            return;
        }
        if !matches!(
            vm.run_language_slice_for_test(1).unwrap(),
            RunState::Yielded
        ) {
            break;
        }
    }
    panic!("{name} completed without yielding the comparison");
}

#[test]
fn both_phases_yield_and_keep_computed_operands_alive() {
    for name in ["=", "<", ">", "<=", ">="] {
        let mut vm = Vm::default();
        let source = expression(name, 130, |i| {
            let j = match name {
                "=" => 0,
                ">" | ">=" => 130 - i,
                _ => i,
            };
            format!("(+ (expt 2 72) {j})")
        });
        enter(&mut vm, name, &source);
        for step in 1..=5 {
            vm.try_collect_garbage().unwrap();
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
            assert!(vm.native_work.is_some(), "{name}/{step}");
        }
        vm.try_collect_garbage().unwrap();
        let RunState::Complete(result) = vm.run_language_slice_for_test(10).unwrap() else {
            panic!("still running")
        };
        assert_eq!(result.values, ["#t"]);
    }
}

#[test]
fn cancel_either_phase_and_reuse_vm() {
    for steps in [1, 4] {
        let mut vm = Vm::default();
        vm.eval("(define result 'original)").unwrap();
        let source = expression("<", 130, |i| format!("{i}"));
        enter(&mut vm, "<", &format!("(set! result {source})"));
        for _ in 0..steps {
            assert!(matches!(
                vm.run_language_slice_for_test(1).unwrap(),
                RunState::Yielded
            ));
        }
        vm.cancel();
        assert_eq!(
            vm.run_language_slice_for_test(1).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert!(vm.native_work.is_none());
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["original"]);
        assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
    }
}

#[test]
fn late_invalid_operand_precedes_false_pair_and_nan() {
    let mut vm = Vm::default();
    for (name, bad, kind) in [
        ("=", "#f", ErrorKind::Assertion),
        ("<", "1+2i", ErrorKind::Type),
        (">", "#f", ErrorKind::Type),
        ("<=", "1+2i", ErrorKind::Type),
        (">=", "#f", ErrorKind::Type),
    ] {
        let source = expression(name, 130, |i| match i {
            0 => "+nan.0".into(),
            129 => bad.into(),
            _ => "42".into(),
        });
        assert_eq!(vm.eval(&source).unwrap_err().kind, kind);
        let nan = expression(name, 130, |i| {
            if i == 129 {
                "+nan.0".into()
            } else {
                format!("{i}")
            }
        });
        assert_eq!(vm.eval(&nan).unwrap().values, ["#f"]);
    }
    for count in [63, 64, 65, 128, 129, 130] {
        for i in [1, count - 1] {
            let source = expression("=", count, |j| {
                if i == j { "0.25".into() } else { "1/4".into() }
            });
            assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
            let source = expression("<", count, |j| {
                if i == j {
                    format!("{}", j - 1)
                } else {
                    format!("{j}")
                }
            });
            assert_eq!(vm.eval(&source).unwrap().values, ["#f"]);
        }
    }
}

#[test]
fn scheduled_false_pair_skips_cost_of_later_wide_numbers() {
    use crate::{ResourceLimits, resources::ResourceBudget};
    let mut vm = Vm::default();
    let source = expression("<", 130, |i| match i {
        0 => "2".into(),
        1 => "1".into(),
        _ => "(expt 2 512)".into(),
    });
    enter(&mut vm, "<", &source);
    vm.attach_budget(Some(
        ResourceBudget::new(ResourceLimits {
            work_units: 32,
            allocation_bytes: 1 << 20,
            source_bytes: 0,
            snapshot_bytes: 0,
        })
        .unwrap(),
    ));
    let RunState::Complete(result) = vm.run_language_slice_for_test(64).unwrap() else {
        panic!("comparison did not finish")
    };
    assert_eq!(result.values, ["#f"]);
}
