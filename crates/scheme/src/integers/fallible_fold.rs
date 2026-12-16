//! Infinite two's-complement folds with a single fallible POD buffer.
use crate::num_bigint_ext::BigUintExt;
use crate::{Error, Result, Vm};
use alloc::vec::Vec;
use num_bigint::{BigInt, BigUint, Sign};
use num_traits::Signed;

#[cfg(target_pointer_width = "64")]
type Word = u64;
#[cfg(not(target_pointer_width = "64"))]
type Word = u32;

pub(super) fn fold(vm: &Vm, operation: &str, inputs: &[BigInt]) -> Result<BigInt> {
    let mut longest = 0;
    let mut bounded = None;
    for input in inputs {
        vm.charge_work(0)?;
        let len = super::native_digits(input).len();
        longest = longest.max(len);
        // A positive AND operand or negative OR operand bounds all high bits.
        if operation == "and" && !input.is_negative() || operation == "ior" && input.is_negative() {
            bounded = Some(bounded.map_or(len, |before: usize| before.min(len)));
        }
    }
    let len = bounded.unwrap_or(longest).saturating_add(1);
    let mut output = Vec::new();
    output
        .try_reserve_exact(len)
        .map_err(|_| Error::allocation_failed("Bitwise result buffer allocation failed"))?;
    output.resize(len, if operation == "and" { Word::MAX } else { 0 });
    for input in inputs {
        let negative = input.is_negative();
        let mut carry = negative;
        let mut digits = super::native_digits(input);
        for (index, result) in output.iter_mut().enumerate() {
            if index % 256 == 0 {
                vm.charge_work(0)?;
            }
            let magnitude = digits.next().unwrap_or(0) as Word;
            let word = if negative {
                let (value, overflow) = (!magnitude).overflowing_add(Word::from(carry));
                carry = overflow;
                value
            } else {
                magnitude
            };
            *result = match operation {
                "and" => *result & word,
                "ior" => *result | word,
                "xor" => *result ^ word,
                _ => unreachable!("validated bitwise fold"),
            };
        }
    }
    let negative = output.last().is_some_and(|word| *word == Word::MAX);
    if negative {
        let mut carry = true;
        for (index, word) in output.iter_mut().enumerate() {
            if index % 256 == 0 {
                vm.charge_work(0)?;
            }
            let (magnitude, overflow) = (!*word).overflowing_add(Word::from(carry));
            *word = magnitude;
            carry = overflow;
        }
    }
    Ok(BigInt::from_biguint(
        if negative { Sign::Minus } else { Sign::Plus },
        BigUint::from_native_words(output),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use num_traits::{One, Zero};

    #[test]
    fn numeric_operands_bitwise_folds_match_integer_oracle_at_word_and_sign_boundaries() {
        let vm = Vm::default();
        let mut cases = vec![BigInt::zero(), BigInt::one(), BigInt::from(-1)];
        for bit in [1usize, 31, 32, 63, 64, 65, 127, 128, 1023, 1024, 1025] {
            let power = BigInt::one() << bit;
            cases.extend([
                &power - 1,
                power.clone(),
                &power + 1,
                -&power - 1,
                -&power,
                -&power + 1,
            ]);
        }
        for operation in ["and", "ior", "xor"] {
            let seed = || {
                if operation == "and" {
                    BigInt::from(-1)
                } else {
                    BigInt::zero()
                }
            };
            assert_eq!(fold(&vm, operation, &[]).unwrap(), seed());
            for left in &cases {
                for right in &cases {
                    let inputs = [left.clone(), right.clone(), BigInt::from(-19)];
                    let expected = inputs.iter().fold(seed(), |a, b| match operation {
                        "and" => a & b,
                        "ior" => a | b,
                        _ => a ^ b,
                    });
                    assert_eq!(
                        fold(&vm, operation, &inputs).unwrap(),
                        expected,
                        "{operation}: {left}, {right}"
                    );
                }
            }
        }
    }
}
