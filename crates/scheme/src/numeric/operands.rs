//! Temporary numeric values have no Scheme heap edges, but can own many buffers.
use crate::{Number, Vm};
use alloc::vec::{IntoIter, Vec};
use num_bigint::BigInt;

pub(crate) enum RetiredOperands {
    Numbers(IntoIter<Number>),
    Integers(IntoIter<BigInt>),
}

impl RetiredOperands {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Numbers(values) => values.len(),
            Self::Integers(values) => values.len(),
        }
    }
    pub(crate) fn advance(&mut self, limit: usize) -> bool {
        for _ in 0..limit {
            let empty = match self {
                Self::Numbers(values) => values.next().is_none(),
                Self::Integers(values) => values.next().is_none(),
            };
            if empty {
                return true;
            }
        }
        false
    }
}

pub(crate) trait Operand: Sized {
    fn retain(vm: &mut Vm, values: Vec<Self>);
}
impl Operand for Number {
    fn retain(vm: &mut Vm, values: Vec<Self>) {
        vm.retire_numeric_operands(RetiredOperands::Numbers(values.into_iter()));
    }
}
impl Operand for BigInt {
    fn retain(vm: &mut Vm, values: Vec<Self>) {
        vm.retire_numeric_operands(RetiredOperands::Integers(values.into_iter()));
    }
}

#[cfg(test)]
mod tests {
    use crate::{RunState, Vm};

    #[test]
    fn numeric_operands_nested_handlers_reuse_vm_and_keep_heap_roots_and_slice_costs() {
        for name in ["+", "gcd", "bitwise-and"] {
            let mut expected_cost = None;
            for slice in [1, 64] {
                let mut vm = Vm::default();
                vm.eval("(define survivor (list 42)) (define (copies n v) (let loop ((n n) (xs '(#f))) (if (= n 0) xs (loop (- n 1) (cons v xs))))) (define bad (copies 257 (expt 2 1023)))").unwrap();
                vm.start(&alloc::format!("(guard (first (else (guard (second (else (car survivor))) (apply bitwise-and bad)))) (apply {name} bad))")).unwrap();
                let mut iterations = 0;
                let result = loop {
                    iterations += 1;
                    assert!(iterations < 100000);
                    if iterations % 97 == 0 {
                        vm.try_collect_garbage().unwrap();
                    }
                    match vm.run_slice(slice).unwrap() {
                        RunState::Complete(result) => break result,
                        RunState::Yielded => (),
                        #[cfg(feature = "std")]
                        _ => panic!("unexpected asynchronous wait"),
                    }
                };
                assert_eq!(result.values, ["42"]);
                if let Some(cost) = expected_cost {
                    assert_eq!(result.statistics.instructions, cost);
                } else {
                    expected_cost = Some(result.statistics.instructions);
                }
                assert_eq!(vm.eval("(+ (car survivor) 1)").unwrap().values, ["43"]);
            }
        }
    }
}
