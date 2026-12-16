use alloc::string::String;
#[cfg(test)]
use alloc::{format, string::ToString};
use crate::num_bigint_ext::{BigUintExt, MagnitudeDivision};
use num_bigint::{BigInt, BigUint, Sign};
use num_rational::BigRational;
use num_traits::ToPrimitive;
use num_traits::Zero;
#[cfg(test)]
use num_traits::{One, Signed};

#[cfg(test)]
fn power10(exponent: i32) -> BigRational {
    let power = BigInt::from(10).pow(exponent.unsigned_abs());
    if exponent < 0 {
        BigRational::new(BigInt::one(), power)
    } else {
        BigRational::from_integer(power)
    }
}

#[cfg(test)]
fn round_significand(value: BigRational, width: u32) -> BigRational {
    if value.is_zero() || width == 0 {
        return BigRational::zero();
    }
    let (mut n, mut d) = (value.numer().abs(), value.denom().clone());
    let mut exponent = n.bits() as i64 - d.bits() as i64;
    let below = if exponent >= 0 {
        n < (&d << exponent as usize)
    } else {
        (&n << (-exponent) as usize) < d
    };
    if below {
        exponent -= 1;
    }
    let shift = exponent - width as i64 + 1;
    if shift < 0 {
        n <<= (-shift) as usize;
    } else {
        d <<= shift as usize;
    }
    let mut q = &n / &d;
    let remainder = n % &d;
    if (&remainder << 1usize) > d || (&remainder << 1usize) == d && q.bit(0) {
        q += 1;
    }
    if value.is_negative() {
        q = -q;
    }
    if shift >= 0 {
        BigRational::from_integer(q << shift as usize)
    } else {
        BigRational::new(q, BigInt::one() << (-shift) as usize)
    }
}

fn allocation(_: alloc::collections::TryReserveError) -> crate::Error {
    crate::Error::allocation_failed("Exact number storage allocation failed")
}

fn shifted(value: &BigUint, bits: i64) -> crate::Result<BigUint> {
    value.try_shift_magnitude(bits).map_err(allocation)
}

fn dyadic_number(
    mut significand: BigUint,
    sign: Sign,
    mut shift: i64,
    exact: bool,
) -> crate::Result<crate::Number> {
    if !exact {
        // The parser uses this branch only for widths below 53. The rounded
        // significand is exactly representable before the final binary scaling.
        let word = significand.to_u64().expect("narrow inexact significand");
        let scaled = libm::scalbn(word as f64, shift as i32);
        return Ok(crate::Number::Inexact(if sign == Sign::Minus {
            -scaled
        } else {
            scaled
        }));
    }
    let mut denominator = BigUint::ONE;
    if shift < 0 {
        let common = shift
            .unsigned_abs()
            .min(significand.trailing_zeros().unwrap_or(0));
        if common != 0 {
            significand = shifted(&significand, -(common as i64))?;
            shift += common as i64;
        }
        if shift != 0 {
            denominator = shifted(&denominator, -shift)?;
        }
    } else if shift != 0 {
        significand = shifted(&significand, shift)?;
    }
    Ok(crate::Number::Exact(BigRational::new_raw(
        BigInt::from_biguint(sign, significand),
        BigInt::from(denominator),
    )))
}

/// Convert the binary64 significand and exponent without a decimal round trip.
pub(crate) fn exact_binary64(value: f64) -> crate::Result<crate::Number> {
    if !value.is_finite() {
        return Err(crate::Error::try_message(
            crate::ErrorKind::Restriction,
            "Non-finite number has no exact representation",
        ));
    }
    if value == 0.0 {
        return Ok(crate::Number::integer(0));
    }
    let (mantissa, exponent, sign) = num_traits::float::FloatCore::integer_decode(value);
    let low = mantissa.trailing_zeros();
    let odd = mantissa >> low;
    // On a 32-bit target a binary64 significand can need two heap-backed words.
    #[cfg(not(target_pointer_width = "64"))]
    let significand = if odd > u64::from(u32::MAX) {
        let mut words = alloc::vec::Vec::new();
        words.try_reserve_exact(2).map_err(allocation)?;
        words.extend_from_slice(&[odd as u32, (odd >> 32) as u32]);
        BigUint::from_native_words(words)
    } else {
        BigUint::from(odd as u32)
    };
    #[cfg(target_pointer_width = "64")]
    let significand = BigUint::from(odd);
    dyadic_number(
        significand,
        if sign < 0 { Sign::Minus } else { Sign::Plus },
        i64::from(exponent) + i64::from(low),
        true,
    )
}

/// Round the exact decimal once to the requested binary precision, ties to even.
pub(crate) fn round_input(
    value: BigRational,
    width: u64,
    exact: bool,
    limit_bits: u64,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: Option<&crate::Cancellation>,
) -> crate::Result<crate::Number> {
    use core::cmp::Ordering;
    use core::task::Poll;
    debug_assert!(width != 0 && (exact || width < 53));
    if value.is_zero() {
        return Ok(if exact {
            crate::Number::Exact(value)
        } else {
            crate::Number::Inexact(0.0)
        });
    }
    let n = value.numer().magnitude();
    let d = value.denom().magnitude();
    let sign = value.numer().sign();
    let low = n.trailing_zeros().expect("nonzero numerator");
    let d_low = d.trailing_zeros().expect("positive denominator");
    if d_low + 1 == d.bits() && n.bits() - low <= width {
        if exact {
            return Ok(crate::Number::Exact(value));
        }
        return dyadic_number(
            shifted(n, -(low as i64))?,
            sign,
            low as i64 - d_low as i64,
            false,
        );
    }
    // At this precision the rounded value is closer than any different
    // fraction with a denominator that fits the configured exact-number limit.
    if exact && width > n.bits().saturating_add(limit_bits).saturating_add(1) {
        return Err(crate::Error::try_message(
            crate::ErrorKind::Restriction,
            "Exact result exceeds the supported rational size",
        ));
    }
    crate::runtime_costs::integer_bits(
        value
            .numer()
            .bits()
            .max(value.denom().bits())
            .saturating_add(width)
            .saturating_add(1),
        budget,
        cancellation,
    )?;
    let width = i64::try_from(width).map_err(|_| {
        crate::Error::try_message(
            crate::ErrorKind::Restriction,
            "Exact result exceeds the supported rational size",
        )
    })?;
    let mut exponent = n.bits() as i64 - d.bits() as i64;
    let below = if exponent >= 0 {
        n < &shifted(d, exponent)?
    } else {
        &shifted(n, -exponent)? < d
    };
    exponent -= i64::from(below);
    let shift = exponent - width + 1;
    let (n, d) = value.into_raw();
    let (_, mut n) = n.into_parts();
    let (_, mut d) = d.into_parts();
    if shift < 0 {
        n = shifted(&n, -shift)?;
    } else if shift > 0 {
        d = shifted(&d, shift)?;
    }
    let mut division = MagnitudeDivision::new(n, &d).map_err(allocation)?;
    let (mut q, r) = loop {
        if let Some(token) = cancellation {
            token.check()?;
        }
        if let Poll::Ready(pair) = division.advance() {
            break pair;
        }
    };
    let comparison = shifted(&r, 1)?.cmp(&d);
    if comparison == Ordering::Greater || comparison == Ordering::Equal && q.bit(0) {
        q = q.try_mul_add_u32(1, 1).map_err(allocation)?;
    }
    dyadic_number(q, sign, shift, exact)
}

#[cfg(test)]
fn matches(candidate: &BigRational, number: f64, width: u32) -> bool {
    let rounded = if width < 53 {
        round_significand(candidate.clone(), width)
    } else {
        candidate.clone()
    };
    rounded
        .to_f64()
        .is_some_and(|n| n.to_bits() == number.to_bits())
}

#[cfg(test)]
fn decimal_text(mut significand: BigInt, mut scale: i32) -> String {
    while (&significand % 10u32).is_zero() {
        significand /= 10;
        scale -= 1;
    }
    let digits = significand.to_string();
    let exponent = digits.len() as i32 - scale - 1;
    if (-3..7).contains(&exponent) {
        let point = digits.len() as i32 - scale;
        if point <= 0 {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        } else if point >= digits.len() as i32 {
            format!(
                "{}{}.0",
                digits,
                "0".repeat((point - digits.len() as i32) as usize)
            )
        } else {
            let point = point as usize;
            format!("{}.{}", &digits[..point], &digits[point..])
        }
    } else {
        format!(
            "{}.{}E{}",
            &digits[..1],
            if digits.len() == 1 { "0" } else { &digits[1..] },
            exponent
        )
    }
}

#[cfg(test)]
pub(crate) fn format_real(number: f64, precision: Option<u32>) -> String {
    format_real_checked(number, precision, &mut |_, _| Ok(()))
        .expect("unmetered decimal conversion")
}

#[derive(Clone, Copy)]
pub(crate) enum Precision<'a> {
    Small(u32),
    Wide(&'a str),
}

impl Precision<'_> {
    pub(crate) fn binary_width(self) -> u32 {
        match self {
            Self::Small(p) => p,
            Self::Wide(_) => 53,
        }
    }

    pub(crate) fn append(self, text: &mut String, effective_width: u32) -> crate::Result<()> {
        use core::fmt::Write;
        let length = match self {
            Self::Small(_) => 11,
            Self::Wide(digits) => 1 + digits.len(),
        };
        text.try_reserve(length)
            .map_err(|_| crate::Error::allocation_failed("Number text allocation failed"))?;
        text.push('|');
        match self {
            Self::Small(_) => write!(text, "{effective_width}").expect("reserved u32 suffix"),
            Self::Wide(digits) => text.push_str(digits),
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn format_real_checked(
    number: f64,
    precision: Option<u32>,
    charge: &mut impl FnMut(u64, u64) -> crate::Result<()>,
) -> crate::Result<String> {
    format_precise(number, precision.map(Precision::Small), charge)
}

pub(crate) fn format_precise(
    number: f64,
    precision: Option<Precision<'_>>,
    charge: &mut impl FnMut(u64, u64) -> crate::Result<()>,
) -> crate::Result<String> {
    if number.is_finite() && number != 0.0 {
        return crate::finite_decimal::format(number, precision, charge);
    }
    if number.is_nan() {
        return crate::number_text::join(&[if number.is_sign_negative() {
            "-nan.0"
        } else {
            "+nan.0"
        }]);
    }
    if number == f64::INFINITY {
        return crate::number_text::join(&["+inf.0"]);
    }
    if number == f64::NEG_INFINITY {
        return crate::number_text::join(&["-inf.0"]);
    }
    let zero = if number.is_sign_negative() {
        "-0.0"
    } else {
        "0.0"
    };
    let Some(precision) = precision else {
        return crate::number_text::join(&[zero]);
    };
    let mut text = crate::number_text::join(&[zero])?;
    precision.append(&mut text, precision.binary_width().max(1))?;
    Ok(text)
}

#[cfg(test)]
fn reference_format(
    number: f64,
    precision: Option<u32>,
    charge: &mut impl FnMut(u64, u64) -> crate::Result<()>,
) -> crate::Result<String> {
    if number.is_nan() {
        return crate::number_text::join(&[if number.is_sign_negative() {
            "-nan.0"
        } else {
            "+nan.0"
        }]);
    }
    if number == f64::INFINITY {
        return crate::number_text::join(&["+inf.0"]);
    }
    if number == f64::NEG_INFINITY {
        return crate::number_text::join(&["-inf.0"]);
    }
    let bits = number.to_bits();
    let fraction = bits & ((1u64 << 52) - 1);
    let subnormal = bits & (2047u64 << 52) == 0 && fraction != 0;
    let significand = fraction
        | if bits & (2047u64 << 52) != 0 {
            1u64 << 52
        } else {
            0
        };
    let width = match precision {
        Some(p) => p.max(if significand == 0 {
            1
        } else {
            64 - significand.leading_zeros() - significand.trailing_zeros()
        }),
        None if subnormal => 64 - significand.leading_zeros(),
        None => 53,
    };
    let body = if number == 0.0 {
        let zero = if number.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        };
        if precision.is_none() {
            return crate::number_text::join(&[zero]);
        }
        use core::fmt::Write;
        let mut text = String::new();
        text.try_reserve_exact(zero.len() + 11)
            .map_err(|_| crate::Error::allocation_failed("Number text allocation failed"))?;
        write!(text, "{zero}|{width}").expect("reserved zero and precision suffix");
        return Ok(text);
    } else {
        let positive = number.abs();
        let exact = BigRational::from_float(positive).expect("finite nonzero float");
        let mut exponent = libm::floor(libm::log10(positive)) as i32;
        while exact < power10(exponent) {
            exponent -= 1;
        }
        while exact >= power10(exponent + 1) {
            exponent += 1;
        }
        let mut chosen = None;
        for digits in 1..=17 {
            charge(128, 2048)?;
            let scale = digits - exponent - 1;
            let grid = power10(-scale);
            let scaled = &exact / &grid;
            let lower = scaled.to_integer();
            let upper = if scaled.is_integer() {
                lower.clone()
            } else {
                &lower + 1
            };
            let low = BigRational::from_integer(lower.clone()) * &grid;
            let high = BigRational::from_integer(upper.clone()) * &grid;
            let (low_ok, high_ok) = (
                matches(&low, positive, width),
                matches(&high, positive, width),
            );
            if low_ok || high_ok {
                let use_lower = low_ok
                    && (!high_ok
                        || (&exact - &low) < (&high - &exact)
                        || (&exact - &low) == (&high - &exact) && !lower.bit(0));
                chosen = Some(decimal_text(if use_lower { lower } else { upper }, scale));
                break;
            }
        }
        chosen.expect("binary64 has a decimal representation within 17 digits")
    };
    Ok(format!(
        "{}{}{}",
        if number.is_sign_negative() { "-" } else { "" },
        body,
        if precision.is_some() || subnormal {
            format!("|{width}")
        } else {
            String::new()
        }
    ))
}
#[cfg(test)]
mod cost_tests {
    use super::*;
    use crate::{Cancellation, ErrorKind, Number, ResourceLimits, resources::ResourceBudget};

    #[test]
    fn bounded_decimal_matches_rational_oracle_and_work() {
        let mut cases = alloc::vec::Vec::new();
        for exp in [0, 1, 2, 3, 25, 64, 512, 999, 1023, 1060, 1499, 2045, 2046] {
            for f in [
                0,
                1,
                2,
                3,
                15,
                0x123456789abcd,
                (1u64 << 51) - 1,
                1u64 << 51,
                (1u64 << 52) - 2,
                (1u64 << 52) - 1,
            ] {
                let bits = (exp as u64) << 52 | f;
                if bits != 0 {
                    cases.push(bits);
                }
            }
        }
        for i in 0..52 {
            for offset in [-1i64, 0, 1] {
                let f = ((1u64 << i) as i64 + offset) as u64;
                if f != 0 {
                    cases.push(f);
                }
            }
        }
        let mut seed = 0x1234abcd9876u64;
        for _ in 0..4096 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if f64::from_bits(seed).is_finite() && f64::from_bits(seed) != 0.0 {
                cases.push(seed);
            }
        }
        let mut checked = 0;
        for (i, bits) in cases.into_iter().enumerate() {
            for &p in if i < 300 {
                &[
                    None,
                    Some(1),
                    Some(2),
                    Some(17),
                    Some(51),
                    Some(52),
                    Some(53),
                    Some(100),
                ][..]
            } else {
                &[None][..]
            } {
                let n = f64::from_bits(bits);
                let mut a = 0;
                let mut b = 0;
                let old = reference_format(n, p, &mut |work, allocation| {
                    assert_eq!((work, allocation), (128, 2048));
                    a += 1;
                    Ok(())
                })
                .unwrap();
                let new = format_real_checked(n, p, &mut |work, allocation| {
                    assert_eq!((work, allocation), (128, 2048));
                    b += 1;
                    Ok(())
                })
                .unwrap();
                assert_eq!((&new, b), (&old, a), "bits={bits:016x} precision={p:?}");
                checked += 1;
            }
        }
        assert!(checked > 6400);
    }

    fn budget(allocation: u64, work: u64) -> ResourceBudget {
        ResourceBudget::new(ResourceLimits {
            allocation_bytes: allocation,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: work,
        })
        .unwrap()
    }

    #[test]
    fn decimal_grids_reserve_each_search_round_and_skip_special_values() {
        for (number, rounds) in [
            (0.1, 1),
            (1.2345678901234567, 17),
            (0.0, 0),
            (-0.0, 0),
            (f64::NAN, 0),
            (f64::INFINITY, 0),
            (f64::NEG_INFINITY, 0),
        ] {
            let ledger = budget(1 << 20, 1_000_000);
            let actual = format_real_checked(number, None, &mut |work, allocation| {
                ledger.work(work)?;
                ledger.allocate(allocation)
            })
            .unwrap();
            assert_eq!(actual, format_real(number, None));
            assert_eq!(ledger.usage().work_units, rounds * 128);
            assert_eq!(ledger.usage().allocation_bytes, rounds * 2048);
        }
    }

    #[test]
    fn decimal_search_checks_work_before_reserving_workspace() {
        for (allocation, work, domain, consumed) in
            [(1 << 20, 127, "Work", 0), (2047, 10000, "Allocation", 128)]
        {
            let ledger = budget(allocation, work);
            let failure = format_real_checked(1.2345678901234567, None, &mut |work, allocation| {
                ledger.work(work)?;
                ledger.allocate(allocation)
            })
            .unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Resource);
            assert!(failure.message.contains(domain));
            assert_eq!(ledger.usage().work_units, consumed);
            assert_eq!(ledger.usage().allocation_bytes, 0);
        }
    }

    #[test]
    fn decimal_search_polls_cancellation_between_grid_rounds() {
        let token = Cancellation::default();
        let ledger = budget(1 << 20, 1_000_000);
        let mut rounds = 0;
        let failure = format_real_checked(1.2345678901234567, None, &mut |work, allocation| {
            rounds += 1;
            if rounds == 3 {
                token.cancel();
            }
            token.check()?;
            ledger.work(work)?;
            ledger.allocate(allocation)
        })
        .unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Cancelled);
        assert_eq!(rounds, 3);
        assert_eq!(ledger.usage().work_units, 256);
        assert_eq!(ledger.usage().allocation_bytes, 4096);
    }

    #[test]
    fn decimal_complex_components_and_precision_share_the_callers_budget() {
        let ledger = budget(1 << 20, 1_000_000);
        let value = Number::Complex(alloc::boxed::Box::new((
            Number::Inexact(0.1),
            Number::Inexact(0.2),
        )));
        let text = value
            .write_checked(10, Some(53), &mut |work, allocation| {
                ledger.work(work)?;
                ledger.allocate(allocation)
            })
            .unwrap();
        assert_eq!(text, "0.1|53+0.2|53i");
        assert_eq!(ledger.usage().work_units, 256);
        assert_eq!(ledger.usage().allocation_bytes, 4096);
        let failure = value
            .write_checked(10, None, &mut |_, _| {
                Err(crate::Error::new(
                    ErrorKind::Cancelled,
                    "cancelled before conversion",
                ))
            })
            .unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Cancelled);
    }
}
