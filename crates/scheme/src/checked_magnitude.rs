//! Fallible magnitude operations used for angle reduction and projection.
use crate::num_bigint_ext::BigUintExt;
use crate::{Cancellation, Error, Result};
use alloc::collections::TryReserveError;
use alloc::vec::Vec;
use num_bigint::BigUint;
use num_traits::{One, Zero};

#[cfg(target_pointer_width = "64")]
type Word = u64;
#[cfg(target_pointer_width = "64")]
type DoubleWord = u128;
#[cfg(not(target_pointer_width = "64"))]
type Word = u32;
#[cfg(not(target_pointer_width = "64"))]
type DoubleWord = u64;

fn words(value: &BigUint) -> impl ExactSizeIterator<Item = Word> + '_ {
    #[cfg(target_pointer_width = "64")]
    {
        value.iter_u64_digits()
    }
    #[cfg(not(target_pointer_width = "64"))]
    {
        value.iter_u32_digits()
    }
}

pub(super) fn allocation(_: TryReserveError) -> Error {
    Error::allocation_failed("Exact number storage allocation failed")
}

pub(super) fn sum(left: &BigUint, right: &BigUint) -> Result<BigUint> {
    let mut a = words(left);
    let mut b = words(right);
    let len = a.len().max(b.len());
    let mut output = Vec::new();
    output
        .try_reserve_exact(len.saturating_add(1))
        .map_err(allocation)?;
    let mut carry = 0;
    for _ in 0..len {
        let total = DoubleWord::from(a.next().unwrap_or(0))
            + DoubleWord::from(b.next().unwrap_or(0))
            + carry;
        output.push(total as Word);
        carry = total >> Word::BITS;
    }
    if carry != 0 {
        output.push(carry as Word);
    }
    Ok(BigUint::from_native_words(output))
}

/// The caller has established that the minuend is at least the subtrahend.
pub(super) fn difference(larger: &BigUint, smaller: &BigUint) -> Result<BigUint> {
    let larger = words(larger);
    let mut smaller = words(smaller);
    let mut output = Vec::new();
    output.try_reserve_exact(larger.len()).map_err(allocation)?;
    let mut borrow = false;
    for word in larger {
        let (delta, first) = word.overflowing_sub(smaller.next().unwrap_or(0));
        let (delta, second) = delta.overflowing_sub(Word::from(borrow));
        borrow = first || second;
        output.push(delta);
    }
    debug_assert!(!borrow);
    Ok(BigUint::from_native_words(output))
}

pub(super) fn product(
    left: &BigUint,
    right: &BigUint,
    cancel: Option<&Cancellation>,
) -> Result<BigUint> {
    crate::arithmetic_slice::finish(sliced_product(
        left,
        right,
        cancel,
        &mut crate::arithmetic_slice::ArithmeticSlice::new(),
    ))
}

pub(super) async fn sliced_product(
    left: &BigUint,
    right: &BigUint,
    cancel: Option<&Cancellation>,
    slice: &mut crate::arithmetic_slice::ArithmeticSlice,
) -> Result<BigUint> {
    if left.is_zero() || right.is_zero() {
        return Ok(BigUint::ZERO);
    }
    if left.is_one() {
        return right.try_clone_magnitude().map_err(allocation);
    }
    if right.is_one() {
        return left.try_clone_magnitude().map_err(allocation);
    }
    let (a, b) = if left.bits() <= right.bits() {
        (left, right)
    } else {
        (right, left)
    };
    let count = words(a).len().saturating_add(words(b).len());
    let mut output = Vec::new();
    output.try_reserve_exact(count).map_err(allocation)?;
    output.resize(count, 0);
    for (i, x) in words(a).enumerate() {
        if let Some(token) = cancel {
            token.check()?;
        }
        let mut carry = 0;
        let mut digits = words(b);
        for group in output[i..i + words(b).len()].chunks_mut(256) {
            slice.account(group.len()).await;
            for target in group {
                let y = digits.next().expect("known magnitude length");
                let total =
                    DoubleWord::from(x) * DoubleWord::from(y) + DoubleWord::from(*target) + carry;
                *target = total as Word;
                carry = total >> Word::BITS;
            }
        }
        output[i + words(b).len()] = carry as Word;
    }
    Ok(BigUint::from_native_words(output))
}
