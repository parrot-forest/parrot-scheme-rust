use crate::native_work::NativeWork;
use crate::primitives::Action;
use crate::{Error, Number, Result, Vm};
use core::cmp::Ordering;
use core::task::Poll;
use crate::num_bigint_ext::{BigUintExt, MagnitudeDivision};
use num_bigint::{BigInt, BigUint, Sign};
use num_rational::BigRational;
use num_traits::Zero;

#[derive(Clone, Copy)]
enum Mode {
    Floor,
    Ceiling,
    Truncate,
    NearestEven,
}

pub(crate) struct ExactRounding {
    mode: Mode,
    division: MagnitudeDivision,
    sign: Sign,
    denominator: BigUint,
}

fn allocation(_: alloc::collections::TryReserveError) -> Error {
    Error::allocation_failed("Exact rounding allocation failed")
}

pub(super) fn start(vm: &mut Vm, name: &str, operand: Number) -> Result<Action> {
    let mode = match name {
        "floor" => Mode::Floor,
        "ceiling" => Mode::Ceiling,
        "truncate" => Mode::Truncate,
        "round" => Mode::NearestEven,
        _ => unreachable!("rounding primitive already selected"),
    };
    let result = match operand {
        Number::Inexact(value) => Number::Inexact(match mode {
            Mode::Floor => libm::floor(value),
            Mode::Ceiling => libm::ceil(value),
            Mode::Truncate => libm::trunc(value),
            Mode::NearestEven => libm::rint(value),
        }),
        Number::Exact(ratio) => {
            crate::runtime_costs::rationals(vm, &[&ratio], || Ok(()))?;
            if ratio.is_integer() {
                Number::Exact(ratio)
            } else {
                let (numerator, denominator) = ratio.into_raw();
                let (mut sign, magnitude) = numerator.into_parts();
                let (denominator_sign, denominator) = denominator.into_parts();
                if denominator_sign == Sign::Minus {
                    sign = -sign;
                }
                let division =
                    MagnitudeDivision::new(magnitude, &denominator).map_err(allocation)?;
                let mut work = ExactRounding {
                    mode,
                    division,
                    sign,
                    denominator,
                };
                match work.advance(vm)? {
                    Some(value) => value,
                    None => return super::run_work(vm, NativeWork::ExactRounding(work)),
                }
            }
        }
        Number::Complex(_) => unreachable!("real operand already checked"),
    };
    Action::return_values([vm.num(result)?])
}

impl ExactRounding {
    pub(crate) fn name(&self) -> &'static str {
        match self.mode {
            Mode::Floor => "floor",
            Mode::Ceiling => "ceiling",
            Mode::Truncate => "truncate",
            Mode::NearestEven => "round",
        }
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        vm.charge_work(0)?;
        let Poll::Ready((mut quotient, remainder)) = self.division.advance() else {
            return Ok(None);
        };
        let increment = match self.mode {
            Mode::Truncate => false,
            Mode::Floor => self.sign == Sign::Minus && !remainder.is_zero(),
            Mode::Ceiling => self.sign == Sign::Plus && !remainder.is_zero(),
            Mode::NearestEven => {
                let twice = remainder.try_shift_magnitude(1).map_err(allocation)?;
                match twice.cmp(&self.denominator) {
                    Ordering::Less => false,
                    Ordering::Equal => quotient.bit(0),
                    Ordering::Greater => true,
                }
            }
        };
        if increment {
            quotient = quotient.try_mul_add_u32(1, 1).map_err(allocation)?;
        }
        Ok(Some(Number::Exact(BigRational::from_integer(
            BigInt::from_biguint(self.sign, quotient),
        ))))
    }
}

#[cfg(test)]
mod tests {
    use crate::{ErrorKind, RunState, Vm};

    fn pending(name: &str) -> Vm {
        let mut vm = Vm::default();
        vm.eval(
            "(define base (expt 2 4096))
                 (define q (/ (- (* base (+ base 2)) 1) base))
                 (define saved 'old)",
        )
        .unwrap();
        vm.start(&alloc::format!("(set! saved ({name} q))"))
            .unwrap();
        for _ in 0..64 {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            if vm
                .native_work
                .as_ref()
                .is_some_and(|work| work.name() == name)
            {
                return vm;
            }
        }
        panic!("wide rational did not suspend during {name}");
    }

    #[test]
    fn wide_rounding_resumes_across_collection() {
        for (name, addend) in [("floor", 1), ("truncate", 1), ("ceiling", 2), ("round", 2)] {
            let mut vm = pending(name);
            let mut resumed = 0;
            while vm.native_work.is_some() {
                vm.try_collect_garbage().unwrap();
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                resumed += 1;
                assert!(resumed < 1024);
            }
            assert!(resumed > 1);
            while matches!(vm.run_slice(8).unwrap(), RunState::Yielded) {}
            assert_eq!(
                vm.eval(&alloc::format!("(= saved (+ base {addend}))"))
                    .unwrap()
                    .values,
                ["#t"]
            );
        }
    }

    #[test]
    fn cancelling_wide_rounding_preserves_prior_binding_and_allows_retry() {
        let mut vm = pending("round");
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        vm.cancellation.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(vm.native_work.is_none());
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(and (eq? saved 'old) (= (round q) (+ base 2)))")
                .unwrap()
                .values,
            ["#t"]
        );
    }
}
