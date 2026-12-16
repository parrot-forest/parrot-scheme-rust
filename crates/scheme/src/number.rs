use crate::{Error, ErrorKind, Result};
use alloc::{borrow::Cow, boxed::Box, string::String};
use core::cmp::Ordering;
use core::task::Poll;
use crate::num_bigint_ext::{BigUintExt, MagnitudeDivision, MagnitudeGcd};
use num_bigint::{BigInt, BigUint, Sign};
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

#[derive(Clone, PartialEq)]
pub enum Number {
    Exact(BigRational),
    Inexact(f64),
    Complex(Box<(Number, Number)>),
}

// Preserve the public Debug representation while rendering exact integers through
// the same checked decimal conversion used by the Scheme writer.
impl core::fmt::Debug for Number {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Exact(value) => f.debug_tuple("Exact").field(&DebugRatio(value)).finish(),
            Self::Inexact(value) => f.debug_tuple("Inexact").field(value).finish(),
            Self::Complex(pair) => f.debug_tuple("Complex").field(pair).finish(),
        }
    }
}

struct DebugRatio<'a>(&'a BigRational);

impl core::fmt::Debug for DebugRatio<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Ratio")
            .field("numer", &DebugInteger(self.0.numer()))
            .field("denom", &DebugInteger(self.0.denom()))
            .finish()
    }
}

struct DebugInteger<'a>(&'a BigInt);

impl core::fmt::Debug for DebugInteger<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::fmt::Display;
        if let Some(value) = self.0.to_i128() {
            return Display::fmt(&value, f);
        }
        let text = crate::number_text::integer(self.0, 10, &mut || Ok(()))
            .map_err(|_| core::fmt::Error)?;
        f.pad_integral(
            self.0.sign() != Sign::Minus,
            "",
            text.strip_prefix('-').unwrap_or(&text),
        )
    }
}

pub(crate) struct NumericPrefix<'a> {
    pub(crate) body: &'a str,
    pub(crate) radix: u32,
    pub(crate) exact: Option<bool>,
    explicit_radix: bool,
}
pub(crate) fn decimal_exponent_marker(byte: u8) -> bool {
    matches!(byte.to_ascii_lowercase(), b'e' | b's' | b'f' | b'd' | b'l')
}

impl<'a> NumericPrefix<'a> {
    pub(crate) fn parse(token: &'a str, default_radix: u32) -> Option<Self> {
        let mut t = token;
        let mut radix = default_radix;
        let mut exact = None;
        let mut seen_radix = false;
        while t.starts_with('#') && t.len() >= 2 {
            match t.as_bytes()[1].to_ascii_lowercase() {
                b'e' | b'i' if exact.is_none() => {
                    exact = Some(t.as_bytes()[1].eq_ignore_ascii_case(&b'e'))
                }
                b'b' | b'o' | b'd' | b'x' if !seen_radix => {
                    radix = match t.as_bytes()[1].to_ascii_lowercase() {
                        b'b' => 2,
                        b'o' => 8,
                        b'x' => 16,
                        _ => 10,
                    };
                    seen_radix = true;
                }
                b'e' | b'i' | b'b' | b'o' | b'd' | b'x' => {
                    return None;
                }
                _ => break,
            }
            t = &t[2..];
        }
        Some(Self {
            body: t,
            radix,
            exact,
            explicit_radix: seen_radix,
        })
    }
}

pub(crate) fn copy_integer(integer: &BigInt) -> Result<BigInt> {
    let magnitude = integer
        .magnitude()
        .try_clone_magnitude()
        .map_err(|_| Error::allocation_failed("Exact number storage allocation failed"))?;
    Ok(BigInt::from_biguint(integer.sign(), magnitude))
}

fn normalize_exponent(text: &str) -> Result<Cow<'_, str>> {
    let marker = |c| matches!(c, 's' | 'S' | 'f' | 'F' | 'd' | 'D' | 'l' | 'L');
    let Some(first) = text.find(marker) else {
        return Ok(Cow::Borrowed(text));
    };
    let mut normalized = String::new();
    normalized
        .try_reserve_exact(text.len())
        .map_err(|_| Error::allocation_failed("Numeric input storage allocation failed"))?;
    normalized.push_str(&text[..first]);
    normalized.extend(
        text[first..]
            .chars()
            .map(|c| if marker(c) { 'e' } else { c }),
    );
    Ok(Cow::Owned(normalized))
}

// Reduce either small component without cloning the other magnitude for a general GCD.
fn reduce_by_word(magnitude: num_bigint::BigUint, word: u32) -> (num_bigint::BigUint, u32) {
    let rem = (&magnitude % word)
        .to_u32()
        .expect("remainder fits divisor");
    let common = num_integer::Integer::gcd(&word, &rem);
    if common == 1 {
        (magnitude, word)
    } else {
        (magnitude / common, word / common)
    }
}

/// Storage for a general (both components wider than u32) literal reduction.
pub(crate) struct LiteralReduction {
    sign: Sign,
    numerator: BigUint,
    denominator: BigUint,
    phase: ReductionPhase,
}

enum ReductionPhase {
    Gcd(MagnitudeGcd),
    Numerator {
        gcd: BigUint,
        division: MagnitudeDivision,
    },
    Denominator(MagnitudeDivision),
}

fn number_allocation<T>(_: T) -> Error {
    Error::allocation_failed("Exact number storage allocation failed")
}

pub(crate) enum Reduction {
    Ready(BigRational),
    Pending(Box<LiteralReduction>),
}

impl Reduction {
    pub(crate) fn new(numerator: BigInt, denominator: BigInt) -> Result<Self> {
        if numerator.is_zero() {
            return Ok(Self::Ready(BigRational::from_integer(BigInt::ZERO)));
        }
        if let Some(small) = denominator.to_u32() {
            let (sign, magnitude) = numerator.into_parts();
            let (n, d) = reduce_by_word(magnitude, small);
            return Ok(Self::Ready(BigRational::new_raw(
                BigInt::from_biguint(sign, n),
                d.into(),
            )));
        }
        if let Some(small) = numerator.magnitude().to_u32() {
            let sign = numerator.sign();
            let (_, magnitude) = denominator.into_parts();
            let (d, n) = reduce_by_word(magnitude, small);
            return Ok(Self::Ready(BigRational::new_raw(
                BigInt::from_biguint(sign, n.into()),
                BigInt::from(d),
            )));
        }
        if numerator.magnitude() == denominator.magnitude() {
            return Ok(Self::Ready(BigRational::from_integer(numerator.signum())));
        }
        let (sign, numerator) = numerator.into_parts();
        let (_, denominator) = denominator.into_parts();
        let gcd = MagnitudeGcd::new(&numerator, &denominator).map_err(number_allocation)?;
        let state = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(LiteralReduction {
            sign,
            numerator,
            denominator,
            phase: ReductionPhase::Gcd(gcd),
        })
        .map_err(number_allocation)?;
        Ok(Self::Pending(state))
    }
}

impl LiteralReduction {
    pub(crate) fn advance(&mut self) -> Result<Poll<BigRational>> {
        match &mut self.phase {
            ReductionPhase::Gcd(state) => {
                if let Poll::Ready(gcd) = state.advance() {
                    let n = core::mem::take(&mut self.numerator);
                    let division = MagnitudeDivision::new(n, &gcd).map_err(number_allocation)?;
                    self.phase = ReductionPhase::Numerator { gcd, division };
                }
            }
            ReductionPhase::Numerator { gcd, division } => {
                if let Poll::Ready((n, rest)) = division.advance() {
                    debug_assert!(rest.is_zero());
                    self.numerator = n;
                    let d = core::mem::take(&mut self.denominator);
                    self.phase = ReductionPhase::Denominator(
                        MagnitudeDivision::new(d, gcd).map_err(number_allocation)?,
                    );
                }
            }
            ReductionPhase::Denominator(division) => {
                if let Poll::Ready((d, rest)) = division.advance() {
                    debug_assert!(rest.is_zero());
                    let n = core::mem::take(&mut self.numerator);
                    return Ok(Poll::Ready(BigRational::new_raw(
                        BigInt::from_biguint(self.sign, n),
                        BigInt::from(d),
                    )));
                }
            }
        }
        Ok(Poll::Pending)
    }
}

pub(crate) fn reduced_literal(numerator: BigInt, denominator: BigInt) -> Result<BigRational> {
    match Reduction::new(numerator, denominator)? {
        Reduction::Ready(value) => Ok(value),
        Reduction::Pending(mut state) => loop {
            if let Poll::Ready(value) = state.advance()? {
                return Ok(value);
            }
        },
    }
}

fn append_decimal_zeros(
    mut magnitude: BigUint,
    zeros: u32,
    cancellation: Option<&crate::Cancellation>,
) -> Result<BigUint> {
    let mut offset = 0;
    loop {
        if let Some(token) = cancellation {
            token.check()?;
        }
        if let Poll::Ready(value) = crate::integer_input::read_decimal(
            zeros as usize,
            |_| b'0',
            &mut offset,
            &mut magnitude,
        )? {
            return Ok(value);
        }
    }
}

fn scale_exact_decimal(
    n: BigInt,
    scale: i32,
    cancellation: Option<&crate::Cancellation>,
) -> Result<BigRational> {
    if scale == 0 || n.is_zero() {
        return Ok(BigRational::from_integer(n));
    }
    if scale < 0 {
        let (sign, magnitude) = n.into_parts();
        let scaled = append_decimal_zeros(magnitude, scale.unsigned_abs(), cancellation)?;
        Ok(BigRational::from_integer(BigInt::from_biguint(
            sign, scaled,
        )))
    } else {
        let divisor = append_decimal_zeros(BigUint::ONE, scale as u32, cancellation)?;
        reduced_literal(n, BigInt::from(divisor))
    }
}

// The signed scale must fit BigDecimal's representation after subtracting the exponent.
pub(crate) fn input_decimal_scale(fraction: usize, exponent: Option<i64>) -> Result<i32> {
    exponent
        .and_then(|e| i64::try_from(fraction).ok()?.checked_sub(e))
        .and_then(|scale| i32::try_from(scale).ok())
        .ok_or_else(|| {
            Error::try_message(
                ErrorKind::Restriction,
                "Decimal exponent exceeds representable range",
            )
        })
}

pub(crate) fn check_decimal_order(significant: usize, scale: i32, bits: u64) -> Result<()> {
    let order = significant as i64 - 1 - i64::from(scale);
    if order.unsigned_abs() > bits / 3 + 2 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Decimal magnitude exceeds exact number limit",
        ));
    }
    Ok(())
}

pub(crate) fn charge_mantissa_width(
    digits: usize,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: Option<&crate::Cancellation>,
) -> Result<()> {
    crate::runtime_costs::integer_bits((digits as u64).saturating_mul(4), budget, cancellation)
}

fn mantissa_width(
    digits: &str,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: Option<&crate::Cancellation>,
) -> Result<u64> {
    charge_mantissa_width(digits.len(), budget, cancellation)?;
    let requested = digits.trim_start_matches('0');
    if requested.is_empty() {
        return Ok(0);
    }
    // Widths beyond u64 already exceed the size of any stored numerator or denominator.
    Ok(requested.parse::<u64>().unwrap_or(u64::MAX))
}

fn decimal_syntax(text: &str) -> bool {
    let mut chars = text
        .strip_prefix(['+', '-'])
        .unwrap_or(text)
        .bytes()
        .peekable();
    let mut mantissa_digits = 0;
    while chars.peek().is_some_and(u8::is_ascii_digit) {
        chars.next();
        mantissa_digits += 1;
    }
    if chars.peek() == Some(&b'.') {
        chars.next();
        while chars.peek().is_some_and(u8::is_ascii_digit) {
            chars.next();
            mantissa_digits += 1;
        }
    }
    if mantissa_digits == 0 {
        return false;
    }
    if chars.peek().is_some_and(|c| {
        matches!(
            c,
            b'e' | b'E' | b's' | b'S' | b'f' | b'F' | b'd' | b'D' | b'l' | b'L'
        )
    }) {
        chars.next();
        if chars.peek().is_some_and(|c| matches!(c, b'+' | b'-')) {
            chars.next();
        }
        let mut exponent_digits = 0;
        while chars.peek().is_some_and(u8::is_ascii_digit) {
            chars.next();
            exponent_digits += 1;
        }
        if exponent_digits == 0 {
            return false;
        }
    }
    chars.next().is_none()
}

fn compare_to_zero(value: &BigRational) -> Ordering {
    if value.is_negative() {
        Ordering::Less
    } else if value.is_zero() {
        Ordering::Equal
    } else {
        Ordering::Greater
    }
}

impl Number {
    pub fn integer(value: i64) -> Self {
        Self::Exact(BigRational::from_integer(value.into()))
    }
    pub fn as_integer(&self) -> Result<BigInt> {
        copy_integer(self.integer_ref()?)
    }
    pub(crate) fn into_integer(self) -> Result<BigInt> {
        match self {
            Self::Exact(value) if value.is_integer() => Ok(value.into_raw().0),
            _ => Err(Error::try_message(
                ErrorKind::Type,
                "Expected exact integer",
            )),
        }
    }
    pub(crate) fn integer_ref(&self) -> Result<&BigInt> {
        match self {
            Self::Exact(v) if v.is_integer() => Ok(v.numer()),
            _ => Err(Error::try_message(
                ErrorKind::Type,
                "Expected exact integer",
            )),
        }
    }
    pub fn as_index(&self, maximum: usize) -> Result<usize> {
        self.integer_ref()?
            .to_usize()
            .filter(|v| *v <= maximum)
            .ok_or_else(|| Error::try_message(ErrorKind::Range, "Index outside supported range"))
    }
    pub fn as_f64(&self) -> f64 {
        match self {
            Self::Inexact(v) => *v,
            Self::Complex(_) => f64::NAN,
            Self::Exact(v) => crate::binary_float::binary64(v),
        }
    }
    pub fn bounded(self, bits: u64) -> Result<Self> {
        if let Self::Complex(parts) = self {
            return Self::rectangular(parts.0.bounded(bits)?, parts.1.bounded(bits)?);
        }
        if let Self::Exact(v) = &self {
            if (v.numer().bits() > bits && crate::integers::bit_length(v.numer()) > bits)
                || v.denom().bits() > bits
            {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Exact number size limit exceeded",
                ));
            }
        }
        Ok(self)
    }
    pub(crate) fn calculate(&self, rhs: &Self, op: char, bits: u64) -> Result<Self> {
        if matches!(self, Self::Complex(_)) || matches!(rhs, Self::Complex(_)) {
            return crate::complex::calculate(self, rhs, op, bits);
        }
        let value = match (self, rhs) {
            (Self::Exact(a), Self::Exact(b)) => {
                if op == '/' && b.is_zero() {
                    return Err(Error::try_message(
                        ErrorKind::Numeric,
                        "Exact division by zero",
                    ));
                }
                Self::Exact(match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' if a.is_integer() && b.is_integer() => {
                        BigRational::from_integer(a.numer() * b.numer())
                    }
                    '*' => a * b,
                    '/' => a / b,
                    _ => unreachable!(),
                })
            }
            _ => {
                let a = self.as_f64();
                let b = rhs.as_f64();
                let binary = |a: f64, b: f64| match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    '/' => a / b,
                    _ => unreachable!(),
                };
                if matches!(self, Self::Inexact(_)) && matches!(rhs, Self::Inexact(_)) {
                    Self::Inexact(binary(a, b))
                } else {
                    let precise = if let Self::Exact(n) = self {
                        n
                    } else if let Self::Exact(n) = rhs {
                        n
                    } else {
                        unreachable!()
                    };
                    let exact_left = matches!(self, Self::Exact(_));
                    let floating = if exact_left { b } else { a };
                    let proxy = precise.numer().signum().to_f64().expect("integer sign");
                    let approximate = || {
                        if exact_left {
                            binary(proxy, b)
                        } else {
                            binary(a, proxy)
                        }
                    };
                    if precise.is_integer() && precise.numer().bits() <= 53 {
                        Self::Inexact(binary(a, b))
                    } else if !floating.is_finite() || op == '/' && rhs.is_zero() {
                        Self::Inexact(approximate())
                    } else {
                        let exact = |n: &Self| match n {
                            Self::Exact(n) => n.clone(),
                            Self::Inexact(n) => {
                                BigRational::from_float(*n).expect("finite operand")
                            }
                            _ => unreachable!(),
                        };
                        let (x, y) = (exact(self), exact(rhs));
                        let result = match op {
                            '+' => x + y,
                            '-' => x - y,
                            '*' => x * y,
                            '/' => x / y,
                            _ => unreachable!(),
                        };
                        if result.is_zero() {
                            Self::Inexact(if matches!(op, '+' | '-') && !precise.is_zero() {
                                0.0
                            } else {
                                approximate()
                            })
                        } else {
                            Self::Inexact(Self::Exact(result).as_f64())
                        }
                    }
                }
            }
        };
        value.bounded(bits)
    }
    pub(crate) fn compare(&self, rhs: &Self) -> Option<Ordering> {
        match (self, rhs) {
            (Self::Exact(a), Self::Exact(b)) if b.is_zero() => Some(compare_to_zero(a)),
            (Self::Exact(a), Self::Exact(b)) if a.is_zero() => Some(compare_to_zero(b).reverse()),
            (Self::Exact(a), Self::Exact(b)) => Some(a.cmp(b)),
            (Self::Exact(a), Self::Inexact(b)) => {
                if *b == 0.0 {
                    Some(compare_to_zero(a))
                } else if b.is_nan() {
                    None
                } else if *b == f64::INFINITY {
                    Some(Ordering::Less)
                } else if *b == f64::NEG_INFINITY {
                    Some(Ordering::Greater)
                } else {
                    Some(crate::binary_float::compare_finite(a, *b))
                }
            }
            (Self::Inexact(_), Self::Exact(_)) => rhs.compare(self).map(Ordering::reverse),
            (Self::Inexact(a), Self::Inexact(b)) => a.partial_cmp(b),
            _ => None,
        }
    }
    pub fn write(&self) -> String {
        self.write_checked(10, None, &mut |_, _| Ok(()))
            .expect("unmetered number conversion")
    }
    #[cfg(test)]
    pub(crate) fn write_precision(&self, precision: u32) -> String {
        self.write_checked(10, Some(precision), &mut |_, _| Ok(()))
            .expect("unmetered precision conversion")
    }
    #[cfg(test)]
    pub(crate) fn write_radix(&self, radix: u32) -> Result<String> {
        self.write_checked(radix, None, &mut |_, _| Ok(()))
    }
    pub(crate) fn write_checked(
        &self,
        radix: u32,
        precision: Option<u32>,
        charge: &mut impl FnMut(u64, u64) -> Result<()>,
    ) -> Result<String> {
        let imaginary = match self {
            Self::Complex(parts) if radix != 10 && parts.0.is_exact() => Some(&parts.1),
            _ => None,
        };
        if let Some(Self::Inexact(y)) = imaginary {
            // The pure-imaginary syntax leaves its real zero implicit and exact.
            return crate::number_text::join(&[if y.is_sign_negative() {
                "#i-0i"
            } else {
                "#i+0i"
            }]);
        }
        let body = self.write_body_checked(
            radix,
            precision.map(crate::decimal::Precision::Small),
            charge,
        )?;
        Ok(if radix == 10 || self.is_exact() {
            body
        } else {
            crate::number_text::join(&["#i", &body])?
        })
    }
    pub(crate) fn needs_precision_suffix(&self) -> bool {
        match self {
            Self::Inexact(x) => x.is_finite(),
            Self::Complex(z) => z.0.needs_precision_suffix() || z.1.needs_precision_suffix(),
            Self::Exact(_) => false,
        }
    }

    pub(crate) fn write_body_checked(
        &self,
        radix: u32,
        precision: Option<crate::decimal::Precision<'_>>,
        charge: &mut impl FnMut(u64, u64) -> Result<()>,
    ) -> Result<String> {
        Ok(match self {
            Self::Exact(n) => {
                let mut poll = || charge(0, 0);
                let numerator = crate::number_text::integer(n.numer(), radix, &mut poll)?;
                if n.is_integer() {
                    numerator
                } else {
                    let denominator = crate::number_text::integer(n.denom(), radix, &mut poll)?;
                    crate::number_text::join(&[&numerator, "/", &denominator])?
                }
            }
            Self::Complex(parts) => {
                let im = parts.1.write_body_checked(radix, precision, charge)?;
                let re = parts.0.write_body_checked(radix, precision, charge)?;
                let separator = if im.starts_with(['+', '-']) { "" } else { "+" };
                crate::number_text::join(&[&re, separator, &im, "i"])?
            }
            Self::Inexact(v) if radix == 10 || !v.is_finite() => {
                crate::decimal::format_precise(*v, precision, charge)?
            }
            Self::Inexact(v) if *v == 0.0 && v.is_sign_negative() => {
                crate::number_text::join(&["-0"])?
            }
            Self::Inexact(v) => Self::Exact(
                BigRational::from_float(*v).expect("finite binary64 has an exact rational value"),
            )
            .write_body_checked(radix, None, charge)?,
        })
    }
    #[cfg(test)]
    pub(crate) fn parse(token: &str, bits: u64) -> Result<Option<Self>> {
        Self::parse_radix(token, bits, 10)
    }
    #[cfg(test)]
    pub(crate) fn parse_radix(token: &str, bits: u64, default_radix: u32) -> Result<Option<Self>> {
        Self::parse_radix_with_resources(token, bits, default_radix, None, None)
    }
    pub(crate) fn charge_parse(
        token: &str,
        budget: Option<&crate::resources::ResourceBudget>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        if let Some(token) = cancellation {
            token.check()?;
        }
        if let Some(budget) = budget {
            budget.allocate(64u64.saturating_add((token.len() as u64).saturating_mul(6)))?;
        }
        Ok(())
    }

    pub(crate) fn parse_radix_with_resources(
        token: &str,
        bits: u64,
        default_radix: u32,
        budget: Option<&crate::resources::ResourceBudget>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<Option<Self>> {
        Self::charge_parse(token, budget, cancellation)?;
        let NumericPrefix {
            body: t,
            radix,
            exact,
            explicit_radix: seen_radix,
        } = NumericPrefix::parse(token, default_radix)
            .ok_or_else(|| Error::try_message(ErrorKind::Reader, "Invalid numeric prefix"))?;
        let bad = || Error::try_message(ErrorKind::Reader, "Invalid number syntax");
        let signed = t.strip_prefix(['+', '-']);
        let candidate = seen_radix
            || exact.is_some()
            || default_radix != 10
            || signed.is_some_and(|s| s.eq_ignore_ascii_case("i"))
            || t.starts_with(|c: char| c.is_ascii_digit())
            || t.strip_prefix(['+', '-', '.'])
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
            || signed.and_then(|s| s.as_bytes().get(..5)).is_some_and(|s| {
                s.eq_ignore_ascii_case(b"inf.0") || s.eq_ignore_ascii_case(b"nan.0")
            });
        if token == "..." || !candidate {
            return Ok(None);
        }
        let limit = crate::reader::MAX_NUMERIC_TOKEN;
        if token.len() > limit && token.encode_utf16().take(limit + 1).count() > limit {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Numeric token exceeds length limit",
            ));
        }
        let component = |text| Self::parse_real(text, radix, exact, bits, budget, cancellation);
        if let Some((radius, angle)) = t.split_once('@') {
            if angle.contains('@') {
                return Err(bad());
            }
            let r = component(radius)?;
            let a = component(angle)?;
            return Self::finish_polar(r, a, exact, budget, cancellation).map(Some);
        }
        if let Some(body) = t.strip_suffix(['i', 'I']) {
            let mut split = None;
            for (index, ch) in body.bytes().enumerate().skip(1) {
                if let Some(token) = cancellation.filter(|_| index % 256 == 0) {
                    token.check()?;
                }
                if matches!(ch, b'+' | b'-')
                    && !(radix == 10 && decimal_exponent_marker(body.as_bytes()[index - 1]))
                {
                    split = Some(index);
                }
            }
            let (real, imag) = if let Some(index) = split {
                (component(&body[..index])?, &body[index..])
            } else if body.starts_with(['+', '-']) {
                (Self::integer(0), body)
            } else {
                return Err(bad());
            };
            let imag = component(match imag {
                "+" => "+1",
                "-" => "-1",
                other => other,
            })?;
            return Ok(Some(Self::rectangular(real, imag)?));
        }
        component(t).map(Some)
    }

    pub(crate) fn finish_polar(
        radius: Self,
        angle: Self,
        exact: Option<bool>,
        budget: Option<&crate::resources::ResourceBudget>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<Self> {
        if exact == Some(true) && radius.is_zero() {
            return Ok(radius);
        }
        let value = crate::complex::polar(radius, angle, budget, cancellation)?;
        if exact == Some(true) && !value.is_exact() {
            return Err(Error::try_message(
                ErrorKind::Reader,
                "Invalid number syntax",
            ));
        }
        Ok(value)
    }

    pub(crate) fn parse_real(
        mut t: &str,
        radix: u32,
        exact: Option<bool>,
        bits: u64,
        budget: Option<&crate::resources::ResourceBudget>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<Self> {
        let bad = || Error::try_message(ErrorKind::Reader, "Invalid number syntax");
        let mut width = None;
        if let Some((value, precision)) = t.split_once('|') {
            if radix != 10
                || !decimal_syntax(value)
                || precision.is_empty()
                || !precision.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(bad());
            }
            width = Some(mantissa_width(precision, budget, cancellation)?);
            t = value;
        }
        let special = t.strip_prefix(['+', '-']);
        if let Some(special) =
            special.filter(|s| s.eq_ignore_ascii_case("inf.0") || s.eq_ignore_ascii_case("nan.0"))
        {
            if exact == Some(true) {
                return Err(Error::try_message(
                    ErrorKind::Reader,
                    "Invalid exact nonfinite number",
                ));
            }
            let magnitude = if special.eq_ignore_ascii_case("nan.0") {
                f64::NAN
            } else {
                f64::INFINITY
            };
            let value = if t.starts_with('-') {
                -magnitude
            } else {
                magnitude
            };
            return Ok(Self::Inexact(value));
        }
        let integer = |s: &str| {
            let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
            if digits.is_empty() {
                return Err(bad());
            }
            for block in digits.as_bytes().chunks(256) {
                if let Some(token) = cancellation {
                    token.check()?;
                }
                if !block.iter().all(|&c| char::from(c).is_digit(radix)) {
                    return Err(bad());
                }
            }
            crate::runtime_costs::integer_bits(
                (digits.len() as u64).saturating_mul((32 - (radix - 1).leading_zeros()) as u64),
                budget,
                cancellation,
            )?;
            let sign = if s.starts_with('-') {
                num_bigint::Sign::Minus
            } else {
                num_bigint::Sign::Plus
            };
            if digits.len() <= usize::BITS as usize {
                if let Ok(word) = usize::from_str_radix(digits, radix) {
                    return Ok(BigInt::from_biguint(sign, word.into()));
                }
            }
            let mut conversion = crate::integer_input::IntegerDigits::new(digits.len(), radix);
            loop {
                if let core::task::Poll::Ready(value) = conversion.read(digits.as_bytes())? {
                    return Ok(BigInt::from_biguint(sign, value));
                }
                if let Some(token) = cancellation {
                    token.check()?;
                }
            }
        };
        let rational = if let Some((a, b)) = t.split_once('/') {
            if b.starts_with(['+', '-']) {
                return Err(bad());
            }
            let n = integer(a)?;
            let d = integer(b)?;
            if d.is_zero() {
                return Err(bad());
            }
            reduced_literal(n, d)?
        } else if radix == 10
            && (width.is_some()
                || t.contains(['.', 'e', 'E', 's', 'S', 'f', 'F', 'd', 'D', 'l', 'L']))
        {
            let normalized = normalize_exponent(t)?;
            let t = normalized.as_ref();
            let nearest = t.parse::<f64>().map_err(|_| bad())?;
            if width == Some(0) {
                return Ok(if exact == Some(true) {
                    Self::integer(0)
                } else {
                    Self::Inexact(libm::copysign(0.0, nearest))
                });
            }
            if exact != Some(true)
                && (width.is_none_or(|n| n >= 53) || !nearest.is_finite() || nearest == 0.0)
            {
                return Ok(Self::Inexact(nearest));
            }
            let (mantissa, exponent) = t.split_once(['e', 'E']).unwrap_or((t, "0"));
            if exact == Some(true)
                && nearest == 0.0
                && !mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9'))
            {
                return Ok(Self::integer(0));
            }
            crate::runtime_costs::integer_bits(
                (t.len() as u64).saturating_mul(4),
                budget,
                cancellation,
            )?;
            let (a, b) = mantissa.split_once('.').unwrap_or((mantissa, ""));
            if !b.chars().all(|c| c.is_ascii_digit()) {
                return Err(bad());
            }
            let decimal_scale = input_decimal_scale(b.len(), exponent.parse::<i64>().ok())?;
            let significant_digits = a
                .bytes()
                .chain(b.bytes())
                .skip_while(|byte| !matches!(byte, b'1'..=b'9'))
                .count();
            if exact == Some(true) {
                check_decimal_order(significant_digits, decimal_scale, bits)?;
            }
            crate::runtime_costs::integer_bits(
                (t.len() as u64)
                    .saturating_add(u64::from(decimal_scale.unsigned_abs()))
                    .saturating_mul(4),
                budget,
                cancellation,
            )?;
            let n = if b.is_empty() {
                integer(a)?
            } else {
                integer(&crate::number_text::join(&[a, b])?)?
            };
            let result = scale_exact_decimal(n, decimal_scale, cancellation)?;
            if let Some(width) = width {
                let rounded = crate::decimal::round_input(
                    result,
                    width,
                    exact == Some(true),
                    bits,
                    budget,
                    cancellation,
                )?;
                return match rounded {
                    Self::Inexact(n) => Ok(Self::Inexact(libm::copysign(n, nearest))),
                    value => value.bounded(bits),
                };
            }
            if exact != Some(true) {
                return Ok(Self::Inexact(libm::copysign(
                    Self::Exact(result).as_f64(),
                    nearest,
                )));
            }
            result
        } else {
            BigRational::from_integer(integer(t)?)
        };
        Self::finish_real(rational, bits, exact, t.starts_with('-'))
    }

    pub(crate) fn finish_real(
        rational: BigRational,
        bits: u64,
        exact: Option<bool>,
        negative: bool,
    ) -> Result<Self> {
        let value = Self::Exact(rational).bounded(bits)?;
        if exact != Some(false) {
            return Ok(value);
        }
        let float = match &value {
            Self::Exact(r) if r.is_zero() && negative => -0.0,
            // Converting the integer directly avoids the scratch copies used by rational division.
            Self::Exact(r) if r.is_integer() => {
                r.numer().to_f64().expect("integer converts to binary64")
            }
            _ => value.as_f64(),
        };
        Ok(Self::Inexact(float))
    }
    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Complex(parts) => {
                parts.0.bytes() + parts.1.bytes() + core::mem::size_of::<(Self, Self)>()
            }
            Self::Inexact(_) => 8,
            Self::Exact(v) => {
                (v.numer().bits().div_ceil(8) + v.denom().bits().div_ceil(8)) as usize
            }
        }
    }
    pub(crate) fn is_zero(&self) -> bool {
        match self {
            Self::Complex(parts) => parts.0.is_zero() && parts.1.is_zero(),
            Self::Exact(v) => v.is_zero(),
            Self::Inexact(v) => *v == 0.0,
        }
    }
    pub(crate) fn one() -> Self {
        Self::Exact(BigRational::one())
    }
    pub(crate) fn is_exact(&self) -> bool {
        match self {
            Self::Exact(_) => true,
            Self::Inexact(_) => false,
            Self::Complex(parts) => parts.0.is_exact() && parts.1.is_exact(),
        }
    }
    pub(crate) fn real(&self) -> Result<&Self> {
        if matches!(self, Self::Complex(_)) {
            Err(Error::try_message(
                ErrorKind::Assertion,
                "Expected real number",
            ))
        } else {
            Ok(self)
        }
    }
    pub(crate) fn into_parts(self) -> (Self, Self) {
        match self {
            Self::Complex(parts) => *parts,
            real => (real, Self::integer(0)),
        }
    }
    /// Only the signed canonical quiet NaNs have an eqv?-preserving external form.
    pub(crate) fn has_unrepresentable_nan(&self) -> bool {
        let (real, imaginary) = self.parts();
        [real, imaginary].iter().any(|part| {
            matches!(part, Self::Inexact(n) if n.is_nan() && (n.to_bits() & 0x7fff_ffff_ffff_ffff) != 0x7ff8_0000_0000_0000)
        })
    }
    pub(crate) fn parts(&self) -> (&Self, &Self) {
        static EXACT_ZERO: Number = Number::Exact(BigRational::ZERO);
        match self {
            Self::Complex(parts) => (&parts.0, &parts.1),
            real => (real, &EXACT_ZERO),
        }
    }
    pub(crate) fn rectangular(mut re: Self, mut im: Self) -> Result<Self> {
        re.real()?;
        im.real()?;
        if im.is_exact() && im.is_zero() {
            return Ok(re);
        }
        // An exact real zero with a signed inexact zero lies on the imaginary axis.
        // Its real component distinguishes the two imaginary origins from the real-axis origins.
        if re.is_exact() && re.is_zero() && im.is_zero() {
            return Self::boxed_parts(re, im);
        }
        if !re.is_exact() || !im.is_exact() {
            re = Self::Inexact(re.as_f64());
            im = Self::Inexact(im.as_f64());
        }
        Self::boxed_parts(re, im)
    }
    fn boxed_parts(re: Self, im: Self) -> Result<Self> {
        let parts = <Box<_> as fallible_collections::FallibleBox<_>>::try_new((re, im))
            .map_err(|_| Error::allocation_failed("Complex number storage allocation failed"))?;
        Ok(Self::Complex(parts))
    }
    pub(crate) fn try_copy(&self) -> Result<Self> {
        match self {
            Self::Complex(parts) => Self::boxed_parts(parts.0.try_copy()?, parts.1.try_copy()?),
            Self::Inexact(n) => Ok(Self::Inexact(*n)),
            Self::Exact(n) => Ok(Self::Exact(BigRational::new_raw(
                copy_integer(n.numer())?,
                copy_integer(n.denom())?,
            ))),
        }
    }
    pub(crate) fn converted(&self, exact: bool) -> Result<Self> {
        match self {
            Self::Complex(parts) => {
                Self::rectangular(parts.0.converted(exact)?, parts.1.converted(exact)?)
            }
            _ if !exact => Ok(Self::Inexact(self.as_f64())),
            Self::Exact(_) => self.try_copy(),
            Self::Inexact(n) => crate::decimal::exact_binary64(*n),
        }
    }
    pub(crate) fn negated(mut self) -> Self {
        self.negate_in_place();
        self
    }
    fn negate_in_place(&mut self) {
        match self {
            Self::Exact(n) => *n = -core::mem::replace(n, BigRational::ZERO),
            Self::Inexact(n) => *n = -*n,
            Self::Complex(parts) => {
                parts.0.negate_in_place();
                parts.1.negate_in_place();
            }
        }
    }
    pub(crate) fn numeric_equal(&self, other: &Self) -> bool {
        let (a, b) = self.parts();
        let (c, d) = other.parts();
        a.compare(c) == Some(Ordering::Equal) && b.compare(d) == Some(Ordering::Equal)
    }
    pub(crate) fn equivalent(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Exact(a), Self::Exact(b)) => a == b,
            (Self::Inexact(a), Self::Inexact(b)) => a.to_bits() == b.to_bits(),
            (Self::Complex(a), Self::Complex(b)) => a.0.equivalent(&b.0) && a.1.equivalent(&b.1),
            _ => false,
        }
    }
}
