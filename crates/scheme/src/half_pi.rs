//! Bounds on pi/2 from consecutive sums of the alternating Chudnovsky series.
use crate::arithmetic_slice::ArithmeticSlice;
use crate::checked_magnitude::{allocation, sliced_product, sum};
use crate::{Cancellation, Error, ErrorKind, Result, resources::ResourceBudget};
use alloc::vec::Vec;
use core::task::Poll;
use crate::num_bigint_ext::{BigUintExt, MagnitudeDivision};
use num_bigint::BigUint;

pub(super) struct Precision<'a> {
    pub budget: Option<&'a ResourceBudget>,
    pub cancel: Option<&'a Cancellation>,
    pub slice: ArithmeticSlice,
}

pub(super) fn checked_bits(bits: u64) -> Result<u64> {
    if bits > (i32::MAX as u64 - 16) / 2 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Exact angle exceeds integer index range",
        ));
    }
    Ok(bits)
}

pub(super) fn shift(n: &BigUint, bits: i64) -> Result<BigUint> {
    n.try_shift_magnitude(bits).map_err(allocation)
}

fn increment(n: &BigUint) -> Result<BigUint> {
    sum(n, &BigUint::ONE)
}

impl Precision<'_> {
    fn poll(&self) -> Result<()> {
        if let Some(token) = self.cancel {
            token.check()?;
        }
        Ok(())
    }

    pub fn storage(&self, bits: u64) -> Result<()> {
        self.poll()?;
        if let Some(b) = self.budget {
            let words = 1 + bits / 32;
            b.work(4 * words)?;
            b.allocate(64 + 16 * words)?;
        }
        Ok(())
    }

    pub async fn multiply(&mut self, a: &BigUint, b: &BigUint) -> Result<BigUint> {
        if let Some(ledger) = self.budget {
            ledger.work((a.bits() / 32 + 1).saturating_mul(b.bits() / 32 + 1))?;
        }
        self.storage(a.bits() + b.bits() + 2)?;
        sliced_product(a, b, self.cancel, &mut self.slice).await
    }

    async fn divide(&mut self, n: BigUint, d: &BigUint) -> Result<(BigUint, BigUint)> {
        self.poll()?;
        let mut division = MagnitudeDivision::new(n, d).map_err(allocation)?;
        loop {
            if let Poll::Ready(result) = division.advance() {
                return Ok(result);
            }
            self.poll()?;
            self.slice
                .account(512.max(d.bits().div_ceil(usize::BITS.into()) as usize))
                .await;
        }
    }

    pub async fn div_rem(&mut self, n: BigUint, d: &BigUint) -> Result<(BigUint, BigUint)> {
        if let Some(ledger) = self.budget {
            let quotient_bits = n.bits().saturating_sub(d.bits());
            ledger.work((quotient_bits / 32 + 1).saturating_mul(d.bits() / 32 + 1))?;
        }
        self.storage(n.bits() + d.bits())?;
        self.divide(n, d).await
    }

    // Refine the smaller root first. Its successor, scaled back up, is an
    // upper bound; integer Newton steps decrease to the exact floor.
    async fn scaled_root(&mut self, bits: u64) -> Result<BigUint> {
        let mut x = BigUint::from(100u32);
        if bits == 0 {
            return Ok(x);
        }
        // Reverse the halving sequence without recursion or an extra stack.
        for level in (0..=bits.ilog2()).rev() {
            self.poll()?;
            let width = bits >> level;
            x = shift(&increment(&x)?, (width - width / 2) as i64)?;
            let n = shift(&BigUint::from(10005u32), (2 * width) as i64)?;
            loop {
                let (q, _) = self
                    .divide(n.try_clone_magnitude().map_err(allocation)?, &x)
                    .await?;
                if q >= x {
                    break;
                }
                x = shift(&sum(&x, &q)?, -1)?;
            }
        }
        Ok(x)
    }

    async fn partial_sum(&mut self, mut start: u64, mut end: u64) -> Result<Sum> {
        enum Pending {
            Right(u64, u64),
            Combine(Sum),
        }
        let depth = 1 + (end - start).ilog2() as usize;
        if let Some(ledger) = self.budget {
            ledger.allocate((depth * core::mem::size_of::<Pending>()) as u64)?;
        }
        let mut stack = Vec::new();
        stack.try_reserve_exact(depth).map_err(allocation)?;
        loop {
            while end - start > 1 {
                let mid = start + (end - start) / 2;
                stack.push(Pending::Right(mid, end));
                end = mid;
            }
            self.slice.account(64).await;
            let mut value = self.term(start)?;
            loop {
                match stack.pop() {
                    None => return Ok(value),
                    Some(Pending::Combine(left)) => {
                        value = self.append(&left, &value).await?;
                    }
                    Some(Pending::Right(low, high)) => {
                        stack.push(Pending::Combine(value));
                        start = low;
                        end = high;
                        break;
                    }
                }
            }
        }
    }

    fn term(&self, k: u64) -> Result<Sum> {
        self.poll()?;
        if let Some(b) = self.budget {
            b.allocate(512)?;
        }
        if k == 0 {
            return Ok(Sum {
                p: BigUint::ONE,
                q: BigUint::ONE,
                t: BigUint::from(13_591_409u32),
                negative: false,
            });
        }
        // checked_bits bounds k below 24 million, so all three exact factors fit u128.
        let i = u128::from(k);
        let p = (6 * i - 5) * (2 * i - 1) * (6 * i - 1);
        let q = i * i * i * 10_939_058_860_032_000;
        let t = p * (13_591_409 + 545_140_134 * i);
        Ok(Sum {
            p: from_u128(p)?,
            q: from_u128(q)?,
            t: from_u128(t)?,
            negative: k % 2 == 1,
        })
    }

    async fn append(&mut self, a: &Sum, b: &Sum) -> Result<Sum> {
        let left = self.multiply(&a.t, &b.q).await?;
        let right = self.multiply(&a.p, &b.t).await?;
        let (negative, t) = if a.negative == b.negative {
            (a.negative, sum(&left, &right)?)
        } else if left >= right {
            (a.negative, left - right)
        } else {
            (b.negative, right - left)
        };
        Ok(Sum {
            p: self.multiply(&a.p, &b.p).await?,
            q: self.multiply(&a.q, &b.q).await?,
            t,
            negative,
        })
    }

    async fn scaled_ratio(&mut self, root: &BigUint, partial: &Sum, guard: u64) -> Result<BigUint> {
        let factor = self.multiply(&BigUint::from(213_440u32), root).await?;
        let n = self.multiply(&factor, &partial.q).await?;
        let (q, _) = self.div_rem(n, &partial.t).await?;
        shift(&q, -(guard as i64))
    }

    pub async fn floor(&mut self, bits: u64) -> Result<BigUint> {
        let mut guard = 32;
        loop {
            let working = checked_bits(bits + guard)?;
            crate::runtime_costs::integer_bits(working + 16, self.budget, self.cancel)?;
            let root = self.scaled_root(working).await?;
            let count = 2 * (working / 92 + 2);
            let even = self.partial_sum(0, count).await?;
            let term = self.term(count)?;
            let odd = self.append(&even, &term).await?;
            let lower = self.scaled_ratio(&root, &odd, guard).await?;
            let upper = self.scaled_ratio(&increment(&root)?, &even, guard).await?;
            if lower == upper {
                return Ok(lower);
            }
            guard = checked_bits(guard * 2)?;
        }
    }
}

struct Sum {
    p: BigUint,
    q: BigUint,
    t: BigUint,
    negative: bool,
}

// Construct bounded leaf terms with the vendored fallible magnitude API,
// including on 32-bit hosts.
fn from_u128(n: u128) -> Result<BigUint> {
    let lower = BigUint::from(n as u32);
    if n <= u32::MAX as u128 {
        return Ok(lower);
    }
    sum(&shift(&from_u128(n >> 32)?, 32)?, &lower)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::Ordering;
    #[test]
    fn dynamic_series_polls_host_cancellation() {
        let (token, polls) = Cancellation::after_polls(64);
        let mut precision = Precision {
            slice: ArithmeticSlice::new(),
            budget: None,
            cancel: Some(&token),
        };
        let err = crate::arithmetic_slice::finish(precision.floor(140096)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(polls.0.load(Ordering::SeqCst), 64);
    }
}
