//! Drain variable-length native ownership before dropping the fixed remainder.
//! This never runs Scheme code, dereferences heap handles or allocates.
use super::{NativeWork, PendingWork};

pub(crate) fn vector<T>(values: &mut alloc::vec::Vec<T>) -> bool {
    values.pop().is_none()
}
pub(crate) fn iterator<T>(values: &mut alloc::vec::IntoIter<T>) -> bool {
    values.next().is_none()
}

impl PendingWork {
    /// At most `limit` variable payload steps, followed by a separate fixed
    /// remainder drop at the caller. One structural-equality item has two Values.
    pub(crate) fn retire_slice(&mut self, limit: usize) -> bool {
        for _ in 0..limit {
            if self.retire_step() {
                return true;
            }
        }
        false
    }
    fn retire_step(&mut self) -> bool {
        match self {
            Self::Container(work) => work.retire_step(),
            Self::ListCopy(work) => work.retire_step(),
            Self::ListAppend(work) => work.retire_step(),
            Self::ListApply(work) => work.retire_step(),
            Self::Record(work) => work.retire_step(),
            Self::TableSnapshot(work) => work.retire_step(),
            Self::TableEdit(work) => work.retire_step(),
            Self::EnumSearch(_) | Self::EnumConstruct(_) => true,
            Self::ListSearch(work) => work.retire_step(),
            Self::NumericComparison(work) => work.retire_step(),
            Self::Extrema(work) => vector(&mut work.args),
            Self::StringComparison(work) => vector(&mut work.args),
            Self::CharacterComparison(work) => iterator(&mut work.remaining),
            Self::ScalarEquality(work) => vector(&mut work.args),
            Self::StructuralEquality(work) => work.retire_step(),
            Self::Failure(work) => work.retire_step(),
            Self::StringConstructor(work) => iterator(&mut work.remaining),
            Self::StringAppend(work) => vector(&mut work.inputs),
            Self::Numeric(work) => match &mut **work {
                NativeWork::ArithmeticFold(work) => iterator(&mut work.inputs),
                NativeWork::IntegerFold(work) => iterator(&mut work.inputs),
                NativeWork::Rationalize(work) => vector(&mut work.prefix),
                // Angle reduction has at most 25 pending sums: checked_bits
                // caps working precision below 2^30, count=2*(working/92+2),
                // and partial_sum uses 1+ilog2(count) slots. Other awaited
                // states own fixed numbers or POD buffers, not recursive futures.
                NativeWork::Angle(_)
                | NativeWork::Power(_)
                | NativeWork::ExactRounding(_)
                | NativeWork::ReverseField(_)
                | NativeWork::BitCount(_)
                | NativeWork::FirstBit(_) => true,
            },
            // These hold a fixed number of Values/numbers or POD buffers.
            // A POD buffer is one allocation, not one destructor per element.
            Self::ChunkJoin(_)
            | Self::DecimalText(_)
            | Self::RadixText(_)
            | Self::MemoryLine(_)
            | Self::CommandLine(_)
            | Self::SequenceList(_)
            | Self::ListIndex(_)
            | Self::ListShape(_)
            | Self::TextHash(_)
            | Self::StringCopy(_)
            | Self::Uncaught(_)
            | Self::SymbolText(_)
            | Self::SymbolSpelling(_)
            | Self::BytevectorEqual(_)
            | Self::BytevectorCopy(_)
            | Self::ListConversion(_)
            | Self::IntegerListBytes(_)
            | Self::Utf(_)
            | Self::Casing(_)
            | Self::Normalization(_) => true,
        }
    }
}

#[cfg(test)]
mod native_retirement_tests {
    use super::*;
    use crate::Number;
    use alloc::{boxed::Box, vec};
    #[test]
    fn numeric_operands_rationalize_prefix_is_not_discarded_as_fixed_metadata() {
        let vm = crate::Vm::default();
        let mut rationalize =
            super::super::Rationalize::new(&vm, &Number::integer(3), &Number::integer(1)).unwrap();
        rationalize.prefix = vec![num_bigint::BigInt::from(1u8) << 1023usize; 4096];
        let mut work = PendingWork::Numeric(Box::new(NativeWork::Rationalize(rationalize)));
        let mut last = 4096;
        let mut steps = 0;
        loop {
            let done = work.retire_slice(64);
            let PendingWork::Numeric(state) = &work else {
                unreachable!()
            };
            let NativeWork::Rationalize(state) = &**state else {
                unreachable!()
            };
            let left = state.prefix.len();
            assert!(last - left <= 64);
            assert_eq!(done, left == 0 && last < 64);
            last = left;
            steps += 1;
            if done {
                break;
            }
            assert!(steps < 100);
        }
        assert_eq!(steps, 65);
    }
    #[test]
    fn numeric_fold_retirement_removes_at_most_the_requested_number_of_operands() {
        let value = Number::integer(42);
        for integer in [false, true] {
            let inputs = vec![value.clone(); 4096];
            let mut work = PendingWork::Numeric(Box::new(if integer {
                NativeWork::IntegerFold(super::super::IntegerFold::new(inputs, false))
            } else {
                NativeWork::ArithmeticFold(super::super::ArithmeticFold::new(
                    value.clone(),
                    inputs,
                    '+',
                ))
            }));
            assert!(!work.retire_slice(0));
            for remaining in (0..4096).rev() {
                assert!(!work.retire_slice(1));
                let PendingWork::Numeric(work) = &work else {
                    unreachable!()
                };
                let len = match &**work {
                    NativeWork::IntegerFold(w) => w.inputs.len(),
                    NativeWork::ArithmeticFold(w) => w.inputs.len(),
                    _ => unreachable!(),
                };
                assert_eq!(len, remaining);
            }
            assert!(work.retire_slice(1));
        }
    }
}
