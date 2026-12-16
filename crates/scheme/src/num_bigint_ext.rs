//! Fallible and slice-resumable `BigUint` operations implemented purely over
//! the public API of upstream `num-bigint` (no `[patch.crates-io]` required).

use alloc::collections::TryReserveError;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::mem;
use core::task::Poll;
use num_bigint::BigUint;
use num_traits::Zero;

#[cfg(target_pointer_width = "64")]
pub(crate) type BigDigit = u64;
#[cfg(target_pointer_width = "64")]
type DoubleBigDigit = u128;

#[cfg(not(target_pointer_width = "64"))]
pub(crate) type BigDigit = u32;
#[cfg(not(target_pointer_width = "64"))]
type DoubleBigDigit = u64;

#[inline]
fn native_words(value: &BigUint) -> impl ExactSizeIterator<Item = BigDigit> + '_ {
    #[cfg(target_pointer_width = "64")]
    {
        value.iter_u64_digits()
    }
    #[cfg(not(target_pointer_width = "64"))]
    {
        value.iter_u32_digits()
    }
}

fn clone_words(value: &BigUint) -> Result<Vec<BigDigit>, TryReserveError> {
    if value.is_zero() {
        return Ok(Vec::new());
    }
    let iter = native_words(value);
    let mut words = Vec::new();
    words.try_reserve_exact(iter.len())?;
    words.extend(iter);
    while words.last() == Some(&0) {
        words.pop();
    }
    Ok(words)
}

#[cfg(target_pointer_width = "64")]
fn words_to_biguint(mut words: Vec<BigDigit>) -> BigUint {
    while words.last() == Some(&0) {
        words.pop();
    }
    match words.as_slice() {
        [] => BigUint::ZERO,
        [single] => BigUint::from(*single),
        _ => {
            let mut u32_words = Vec::with_capacity(words.len() * 2);
            for w in words {
                u32_words.push(w as u32);
                u32_words.push((w >> 32) as u32);
            }
            if u32_words.last() == Some(&0) {
                u32_words.pop();
            }
            BigUint::new(u32_words)
        }
    }
}

#[cfg(not(target_pointer_width = "64"))]
fn words_to_biguint(mut words: Vec<BigDigit>) -> BigUint {
    while words.last() == Some(&0) {
        words.pop();
    }
    match words.as_slice() {
        [] => BigUint::ZERO,
        [single] => BigUint::from(*single),
        _ => BigUint::new(words),
    }
}

#[cfg(target_pointer_width = "64")]
fn try_words_to_biguint(mut words: Vec<BigDigit>) -> Result<BigUint, TryReserveError> {
    while words.last() == Some(&0) {
        words.pop();
    }
    match words.as_slice() {
        [] => Ok(BigUint::ZERO),
        [single] => Ok(BigUint::from(*single)),
        _ => {
            let u32_len = words
                .len()
                .checked_mul(2)
                .ok_or_else(|| {
                    let mut v = Vec::<u32>::new();
                    v.try_reserve_exact(usize::MAX).unwrap_err()
                })?;
            let mut u32_words = Vec::new();
            u32_words.try_reserve_exact(u32_len)?;
            for w in words {
                u32_words.push(w as u32);
                u32_words.push((w >> 32) as u32);
            }
            if u32_words.last() == Some(&0) {
                u32_words.pop();
            }
            Ok(BigUint::new(u32_words))
        }
    }
}

#[cfg(not(target_pointer_width = "64"))]
fn try_words_to_biguint(words: Vec<BigDigit>) -> Result<BigUint, TryReserveError> {
    Ok(words_to_biguint(words))
}

#[inline]
fn cmp_slice(a: &[BigDigit], b: &[BigDigit]) -> Ordering {
    match a.len().cmp(&b.len()) {
        Ordering::Equal => a.iter().rev().cmp(b.iter().rev()),
        other => other,
    }
}

#[inline]
fn sub2(a: &mut [BigDigit], b: &[BigDigit]) {
    let mut borrow: bool = false;
    let len = b.len();
    for (ai, &bi) in a[..len].iter_mut().zip(b.iter()) {
        let (d1, b1) = ai.overflowing_sub(bi);
        let (d2, b2) = d1.overflowing_sub(BigDigit::from(borrow));
        *ai = d2;
        borrow = b1 || b2;
    }
    for ai in &mut a[len..] {
        if !borrow {
            break;
        }
        let (d, b1) = ai.overflowing_sub(1);
        *ai = d;
        borrow = b1;
    }
    debug_assert!(!borrow);
}

#[inline]
fn add2(a: &mut [BigDigit], b: &[BigDigit]) -> BigDigit {
    let mut carry: bool = false;
    let len = b.len();
    for (ai, &bi) in a[..len].iter_mut().zip(b.iter()) {
        let (s1, c1) = ai.overflowing_add(bi);
        let (s2, c2) = s1.overflowing_add(BigDigit::from(carry));
        *ai = s2;
        carry = c1 || c2;
    }
    for ai in &mut a[len..] {
        if !carry {
            break;
        }
        let (s, c1) = ai.overflowing_add(1);
        *ai = s;
        carry = c1;
    }
    BigDigit::from(carry)
}

#[inline]
fn sub_mul_digit_same_len(a: &mut [BigDigit], b: &[BigDigit], q: BigDigit) -> BigDigit {
    debug_assert_eq!(a.len(), b.len());
    let mut borrow: DoubleBigDigit = 0;
    let q_wide = DoubleBigDigit::from(q);
    for (ai, &bi) in a.iter_mut().zip(b.iter()) {
        let prod = DoubleBigDigit::from(bi) * q_wide + borrow;
        let prod_lo = prod as BigDigit;
        let prod_hi = prod >> BigDigit::BITS;
        let (diff, underflow) = ai.overflowing_sub(prod_lo);
        *ai = diff;
        borrow = prod_hi + DoubleBigDigit::from(underflow);
    }
    borrow as BigDigit
}

#[inline]
fn div_wide(hi: BigDigit, lo: BigDigit, divisor: BigDigit) -> (BigDigit, BigDigit) {
    debug_assert!(hi < divisor);
    let dividend = (DoubleBigDigit::from(hi) << BigDigit::BITS) | DoubleBigDigit::from(lo);
    let div = DoubleBigDigit::from(divisor);
    ((dividend / div) as BigDigit, (dividend % div) as BigDigit)
}

#[inline]
fn to_doublebigdigit(hi: BigDigit, lo: BigDigit) -> DoubleBigDigit {
    (DoubleBigDigit::from(hi) << BigDigit::BITS) | DoubleBigDigit::from(lo)
}

fn remove_twos(words: &mut Vec<BigDigit>) -> usize {
    let skip = words.iter().take_while(|&&digit| digit == 0).count();
    debug_assert!(skip < words.len());
    if skip != 0 {
        words.copy_within(skip.., 0);
        words.truncate(words.len() - skip);
    }
    let shift = words[0].trailing_zeros();
    if shift != 0 {
        let mut carry = 0;
        for digit in words.iter_mut().rev() {
            let next = *digit << (BigDigit::BITS - shift);
            *digit = (*digit >> shift) | carry;
            carry = next;
        }
        if words.last() == Some(&0) {
            words.pop();
        }
    }
    skip * BigDigit::BITS as usize + shift as usize
}

/// Resumable binary GCD. Scratch buffers retain their capacity until completion.
pub(crate) struct MagnitudeGcd {
    left: Vec<BigDigit>,
    right: Vec<BigDigit>,
    common: usize,
}

impl MagnitudeGcd {
    /// Copies both inputs into fallibly allocated workspace.
    pub(crate) fn new(left: &BigUint, right: &BigUint) -> Result<Self, TryReserveError> {
        let mut left = clone_words(left)?;
        let mut right = clone_words(right)?;
        if left.is_empty() {
            mem::swap(&mut left, &mut right);
        }
        let common = if right.is_empty() {
            0
        } else {
            remove_twos(&mut left).min(remove_twos(&mut right))
        };
        Ok(Self {
            left,
            right,
            common,
        })
    }

    /// Performs bounded subtraction rounds. Stop polling after Ready.
    pub(crate) fn advance(&mut self) -> Poll<BigUint> {
        let mut work = 0;
        while !self.right.is_empty() {
            match cmp_slice(&self.left, &self.right) {
                Ordering::Equal => break,
                Ordering::Less => mem::swap(&mut self.left, &mut self.right),
                Ordering::Greater => {}
            }
            work += self.left.len();
            sub2(&mut self.left, &self.right);
            while self.left.last() == Some(&0) {
                self.left.pop();
            }
            remove_twos(&mut self.left);
            if work >= 512 {
                return Poll::Pending;
            }
        }
        let mut left = mem::take(&mut self.left);
        let common = self.common;
        let whole = common / BigDigit::BITS as usize;
        let shift = (common % BigDigit::BITS as usize) as u32;
        let len = left.len();
        if whole != 0 {
            left.resize(len + whole, 0);
            left.copy_within(..len, whole);
            left[..whole].fill(0);
        }
        if shift != 0 {
            let mut carry = 0;
            for word in &mut left[whole..] {
                let next = *word >> (BigDigit::BITS - shift);
                *word = (*word << shift) | carry;
                carry = next;
            }
            if carry != 0 {
                left.push(carry);
            }
        }
        Poll::Ready(words_to_biguint(left))
    }
}

#[inline]
fn quotient_digit(window: &mut [BigDigit], b: &[BigDigit], a0: BigDigit) -> BigDigit {
    let b0 = b[b.len() - 1];
    let b1 = b[b.len() - 2];
    let a1 = *window.last().unwrap();
    let a2 = window[window.len() - 2];

    let (mut q0, mut r) = if a0 < b0 {
        let (q0, r) = div_wide(a0, a1, b0);
        (q0, r as DoubleBigDigit)
    } else {
        debug_assert!(a0 == b0);
        (BigDigit::MAX, a0 as DoubleBigDigit + a1 as DoubleBigDigit)
    };

    while r <= BigDigit::MAX as DoubleBigDigit
        && to_doublebigdigit(r as BigDigit, a2) < q0 as DoubleBigDigit * b1 as DoubleBigDigit
    {
        q0 -= 1;
        r += b0 as DoubleBigDigit;
    }

    let mut borrow = sub_mul_digit_same_len(window, b, q0);
    if borrow > a0 {
        q0 -= 1;
        borrow -= add2(window, b);
    }
    debug_assert!(borrow == a0);
    q0
}

fn normalized_words(value: &BigUint, shift: u32) -> Result<Vec<BigDigit>, TryReserveError> {
    let iter = native_words(value);
    let mut words = Vec::new();
    words.try_reserve_exact(iter.len() + 1)?;
    if shift == 0 {
        words.extend(iter);
    } else {
        let mut carry = 0;
        for word in iter {
            words.push((word << shift) | carry);
            carry = word >> (BigDigit::BITS - shift);
        }
        if carry != 0 {
            words.push(carry);
        }
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    Ok(words)
}

/// Resumable Knuth Algorithm D division with fallibly allocated scratch buffers.
pub(crate) struct MagnitudeDivision(DivisionState);

enum DivisionState {
    Ready(BigUint, BigUint),
    Word {
        words: Vec<BigDigit>,
        digit: BigDigit,
        next: usize,
        remainder: BigDigit,
    },
    Long {
        words: Vec<BigDigit>,
        divisor: Vec<BigDigit>,
        quotient: Vec<BigDigit>,
        next: usize,
        high: BigDigit,
        shift: u32,
    },
}

impl MagnitudeDivision {
    /// Prepares division by a nonzero magnitude.
    pub(crate) fn new(value: BigUint, divisor: &BigUint) -> Result<Self, TryReserveError> {
        assert!(!divisor.is_zero(), "attempt to divide by zero");
        match value.cmp(divisor) {
            Ordering::Less => return Ok(Self(DivisionState::Ready(BigUint::ZERO, value))),
            Ordering::Equal => return Ok(Self(DivisionState::Ready(BigUint::ONE, BigUint::ZERO))),
            Ordering::Greater => {}
        }
        if divisor == &BigUint::ONE {
            return Ok(Self(DivisionState::Ready(value, BigUint::ZERO)));
        }
        let div_words = clone_words(divisor)?;
        if let [digit] = div_words[..] {
            let words = normalized_words(&value, 0)?;
            let next = words.len();
            return Ok(Self(DivisionState::Word {
                words,
                digit,
                next,
                remainder: 0,
            }));
        }
        let shift = div_words.last().unwrap().leading_zeros();
        let words = normalized_words(&value, shift)?;
        let divisor_norm = normalized_words(divisor, shift)?;
        let next = words.len() - divisor_norm.len() + 1;
        let mut quotient = Vec::new();
        quotient.try_reserve_exact(next)?;
        quotient.resize(next, 0);
        Ok(Self(DivisionState::Long {
            words,
            divisor: divisor_norm,
            quotient,
            next,
            high: 0,
            shift,
        }))
    }

    /// Advances by a bounded group of quotient digits. Stop polling after Ready.
    pub(crate) fn advance(&mut self) -> Poll<(BigUint, BigUint)> {
        match &mut self.0 {
            DivisionState::Ready(q, r) => Poll::Ready((mem::take(q), mem::take(r))),
            DivisionState::Word {
                words,
                digit,
                next,
                remainder,
            } => {
                let end = next.saturating_sub(512);
                for word in words[end..*next].iter_mut().rev() {
                    (*word, *remainder) = div_wide(*remainder, *word, *digit);
                }
                *next = end;
                if end != 0 {
                    return Poll::Pending;
                }
                Poll::Ready((
                    words_to_biguint(mem::take(words)),
                    BigUint::from(*remainder),
                ))
            }
            DivisionState::Long {
                words,
                divisor,
                quotient,
                next,
                high,
                shift,
            } => {
                let end = next.saturating_sub((512 / divisor.len()).max(1));
                for j in (end..*next).rev() {
                    let window = &mut words[j..j + divisor.len()];
                    quotient[j] = quotient_digit(window, divisor, *high);
                    *high = *window.last().unwrap();
                }
                *next = end;
                if end != 0 {
                    return Poll::Pending;
                }
                words.truncate(divisor.len());
                if *shift != 0 {
                    let mut carry = 0;
                    for word in words.iter_mut().rev() {
                        let next = *word << (BigDigit::BITS - *shift);
                        *word = (*word >> *shift) | carry;
                        carry = next;
                    }
                }
                Poll::Ready((
                    words_to_biguint(mem::take(quotient)),
                    words_to_biguint(mem::take(words)),
                ))
            }
        }
    }
}

/// Extension methods on upstream `num_bigint::BigUint` replacing the former local patch.
pub(crate) trait BigUintExt: Sized {
    fn from_native_words(words: Vec<BigDigit>) -> Self;
    fn try_clone_magnitude(&self) -> Result<Self, TryReserveError>;
    fn try_mul_add_u32(self, factor: u32, addend: u32) -> Result<Self, TryReserveError>;
    fn try_shift_magnitude(&self, shift: i64) -> Result<Self, TryReserveError>;
    #[allow(dead_code)]
    fn try_div_rem_magnitude(self, divisor: &Self) -> Result<(Self, Self), TryReserveError>;
    #[allow(dead_code)]
    fn try_gcd_magnitude(&self, other: &Self) -> Result<Self, TryReserveError>;
}

impl BigUintExt for BigUint {
    fn from_native_words(words: Vec<BigDigit>) -> Self {
        words_to_biguint(words)
    }

    fn try_clone_magnitude(&self) -> Result<Self, TryReserveError> {
        let words = clone_words(self)?;
        try_words_to_biguint(words)
    }

    fn try_mul_add_u32(self, factor: u32, addend: u32) -> Result<Self, TryReserveError> {
        if factor == 0 || self.is_zero() {
            return Ok(Self::from(addend));
        }
        let iter = native_words(&self);
        let mut words = Vec::new();
        words.try_reserve_exact(iter.len() + 1)?;
        let mut carry = DoubleBigDigit::from(addend);
        for word in iter {
            let value = DoubleBigDigit::from(word) * DoubleBigDigit::from(factor) + carry;
            words.push(value as BigDigit);
            carry = value >> BigDigit::BITS;
        }
        if carry != 0 {
            words.push(carry as BigDigit);
        }
        try_words_to_biguint(words)
    }

    fn try_shift_magnitude(&self, shift: i64) -> Result<Self, TryReserveError> {
        if self.is_zero() || shift == 0 {
            return self.try_clone_magnitude();
        }
        let bits = if shift > 0 {
            self.bits().saturating_add(shift as u64)
        } else {
            self.bits().saturating_sub(shift.unsigned_abs())
        };
        if bits == 0 {
            return Ok(Self::ZERO);
        }
        let src = clone_words(self)?;
        let width = i64::from(BigDigit::BITS);
        let whole = shift.div_euclid(width);
        let part = shift.rem_euclid(width) as u32;
        let digit = |at: i64| {
            usize::try_from(at)
                .ok()
                .and_then(|i| src.get(i))
                .copied()
                .unwrap_or(0)
        };
        let shifted = |index: usize| {
            let at = index as i64 - whole;
            let low = digit(at) << part;
            if part == 0 {
                low
            } else {
                low | (digit(at - 1) >> (BigDigit::BITS - part))
            }
        };
        let count = (bits - 1) / width as u64 + 1;
        if count == 1 {
            return Ok(Self::from(shifted(0)));
        }
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        let mut words = Vec::new();
        words.try_reserve_exact(count)?;
        words.extend((0..count).map(shifted));
        try_words_to_biguint(words)
    }

    fn try_div_rem_magnitude(self, divisor: &Self) -> Result<(Self, Self), TryReserveError> {
        let mut division = MagnitudeDivision::new(self, divisor)?;
        loop {
            if let Poll::Ready(result) = division.advance() {
                return Ok(result);
            }
        }
    }

    fn try_gcd_magnitude(&self, other: &Self) -> Result<Self, TryReserveError> {
        let mut gcd = MagnitudeGcd::new(self, other)?;
        loop {
            if let Poll::Ready(value) = gcd.advance() {
                return Ok(value);
            }
        }
    }
}
