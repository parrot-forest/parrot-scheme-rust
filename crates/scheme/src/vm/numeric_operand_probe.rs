//! Test-only entry points exercise the production numeric ownership boundary.
use super::{Bundle, Vm};
use crate::{
    ErrorKind, Limits, Number, Result,
    heap::Value,
    native_work::{ArithmeticFold, IntegerFold, NativeWork},
    primitives::Action,
};
use alloc::{boxed::Box, vec};
use num_bigint::BigInt;
use num_rational::BigRational;

pub struct NumericOperandsProbe {
    vm: Vm,
    kind: u8,
    arguments: Option<Bundle>,
    work: Option<NativeWork>,
}

impl NumericOperandsProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        assert!(kind < 16 && width > 1);
        let mut vm = Vm::new(Limits {
            heap_bytes: 32 << 20,
            ..Default::default()
        })?;
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let number = Number::Exact(BigRational::from_integer(BigInt::from(1u8) << 1023usize));
        let (arguments, work) = if !(4..8).contains(&kind) {
            let value = vm.num(number.clone())?;
            let mut arguments = vec![value; width];
            if kind >= 13 {
                let negative = vm.num(number.clone().negated())?;
                for index in (0..width).step_by(2) {
                    arguments[index] = negative.clone();
                }
            }
            if kind < 4 {
                arguments[width - 1] = if kind == 3 {
                    vm.num(Number::Complex(Box::new((number, Number::integer(1)))))?
                } else {
                    Value::Boolean(false)
                };
            }
            (Some(arguments), None)
        } else {
            let numbers = vec![number; width];
            let work = if kind % 2 == 0 {
                NativeWork::ArithmeticFold(ArithmeticFold::new(Number::integer(0), numbers, '+'))
            } else {
                NativeWork::IntegerFold(IntegerFold::new(numbers, false))
            };
            (None, Some(work))
        };
        if matches!(kind, 4 | 5) {
            let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })?;
            budget.allocate(1)?;
            vm.attach_budget(Some(budget));
        }
        Ok(Self {
            vm,
            kind,
            arguments,
            work,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        if let Some(work) = self.work.take() {
            let Action::Work(pending) = crate::numeric::run_work(&mut self.vm, work)? else {
                panic!("running numeric work must be scheduled");
            };
            self.vm.native_work = Some(pending);
            Ok(())
        } else {
            let name = match self.kind {
                0 | 8 => "+",
                1 | 3 | 9 => "gcd",
                2 | 10 | 13 => "bitwise-and",
                11 | 14 => "bitwise-ior",
                12 | 15 => "bitwise-xor",
                _ => unreachable!(),
            };
            self.vm
                .invoke(Value::Primitive(name), self.arguments.take().unwrap())
        }
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.attach_budget(None);
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}
