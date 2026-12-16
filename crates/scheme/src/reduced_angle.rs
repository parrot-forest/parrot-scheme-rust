use crate::checked_magnitude::{allocation, sum};
use crate::half_pi::{Precision, checked_bits, shift};
use crate::num_bigint_ext::BigUintExt;
use crate::{Cancellation, Error, ErrorKind, Number, Result, resources::ResourceBudget};
use num_bigint::{BigInt, Sign};
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

// Big-endian floor((pi/2) * 2^133120), including the integer byte.
const HALF_PI: &[u8; 16641] = include_bytes!("half-pi.bin");
const BITS: u64 = (HALF_PI.len() as u64 - 1) * 8;

pub(crate) struct ReducedAngle {
    radians: f64,
    quadrant: u8,
    tiny: Option<BigRational>,
}

impl ReducedAngle {
    pub(crate) fn new(
        angle: &Number,
        budget: Option<&ResourceBudget>,
        cancel: Option<&Cancellation>,
    ) -> Result<Self> {
        if let Some(direct) = Self::direct(angle)? {
            return Ok(direct);
        }
        crate::arithmetic_slice::finish(Self::reduce(angle, budget, cancel))
    }

    pub(super) fn direct(angle: &Number) -> Result<Option<Self>> {
        let radians = angle.real()?.as_f64();
        let mut direct = Self {
            radians,
            quadrant: 0,
            tiny: None,
        };
        let Number::Exact(exact) = angle else {
            return Ok(Some(direct));
        };
        let n = exact.numer();
        let d = exact.denom();
        if radians.abs() <= 0.5 || (d.is_one() && n.bits() <= 53) {
            if radians.abs() < f64::MIN_POSITIVE {
                let Number::Exact(tiny) = angle.try_copy()? else {
                    unreachable!()
                };
                direct.tiny = Some(tiny);
            }
            return Ok(Some(direct));
        }
        Ok(None)
    }

    pub(super) async fn reduce(
        angle: &Number,
        budget: Option<&ResourceBudget>,
        cancel: Option<&Cancellation>,
    ) -> Result<Self> {
        let Number::Exact(exact) = angle else {
            unreachable!("only exact angles require reduction")
        };
        let n = exact.numer();
        let d = exact.denom();
        let mut bits = n
            .bits()
            .saturating_add(96)
            .saturating_sub(d.bits())
            .max(128);
        let mut precision = Precision {
            budget,
            cancel,
            slice: crate::arithmetic_slice::ArithmeticSlice::new(),
        };
        let twos = d
            .magnitude()
            .trailing_zeros()
            .expect("positive rational denominator");
        loop {
            checked_bits(bits)?;
            let prefix = if bits <= BITS {
                let octets = bits.div_ceil(8) as usize;
                let (_, prefix) = crate::integer_input::binary_field(
                    &HALF_PI[..=octets],
                    false,
                    false,
                    usize::MAX,
                )?
                .into_parts();
                shift(&prefix, bits as i64 - (octets * 8) as i64)?
            } else {
                precision.floor(bits).await?
            };
            let common = twos.min(bits);
            let denominator = shift(d.magnitude(), -(common as i64))?;
            let unit = precision.multiply(&denominator, &prefix).await?;
            let left_shift = bits - common;
            let scaled_bits = n.bits() + left_shift;
            if scaled_bits >= i32::MAX as u64 {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Scaled angle exceeds integer index range",
                ));
            }
            precision.storage(scaled_bits)?;
            let scaled = shift(n.magnitude(), left_shift as i64)?;
            let (mut quotient, mut upper) = precision.div_rem(scaled, &unit).await?;
            let upper_negative = upper.try_shift_magnitude(1).map_err(allocation)? > unit;
            if upper_negative {
                quotient = quotient.try_mul_add_u32(1, 1).map_err(allocation)?;
                upper = unit - &upper;
            }
            // The true scaled remainder lies between signed_upper-error and signed_upper.
            let error = precision.multiply(&quotient, &denominator).await?;
            if error.is_zero() || upper.bits() > error.bits() + 72 {
                let twice = upper.try_shift_magnitude(1).map_err(allocation)?;
                let (negative, magnitude) = if upper_negative {
                    (true, sum(&twice, &error)?)
                } else if twice < error {
                    (true, error - &twice)
                } else {
                    (false, twice - &error)
                };
                let sign = if negative ^ n.is_negative() {
                    Sign::Minus
                } else {
                    Sign::Plus
                };
                let denominator = denominator
                    .try_shift_magnitude(bits as i64 + 1)
                    .map_err(allocation)?;
                let remainder = BigRational::new_raw(
                    BigInt::from_biguint(sign, magnitude),
                    BigInt::from(denominator),
                );
                let radians = crate::binary_float::binary64(&remainder);
                let q = u8::from(quotient.bit(0)) | (u8::from(quotient.bit(1)) << 1);
                let tiny = if radians.abs() < f64::MIN_POSITIVE {
                    let (numerator, denominator) = remainder.into_raw();
                    Some(crate::number::reduced_literal(numerator, denominator)?)
                } else {
                    None
                };
                return Ok(Self {
                    radians,
                    quadrant: if n.is_negative() { (4 - q) & 3 } else { q },
                    tiny,
                });
            }
            let mut next = if bits < BITS {
                (bits * 2).min(BITS)
            } else {
                bits + bits / 2
            };
            let input_precision = n.bits() + 96;
            if input_precision > bits {
                next = next.min((bits + 128).max(input_precision));
            }
            bits = next;
        }
    }

    pub(crate) fn component(&self, cosine: bool) -> f64 {
        let direction = (self.quadrant + u8::from(cosine)) & 3;
        let value = if direction & 1 == 0 {
            crate::strict_math::sin(self.radians)
        } else {
            crate::strict_math::cos(self.radians)
        };
        if direction >= 2 { -value } else { value }
    }

    pub(crate) fn tiny_component(&self, cosine: bool) -> Option<(&BigRational, bool)> {
        let direction = (self.quadrant + u8::from(cosine)) & 3;
        self.tiny
            .as_ref()
            .filter(|_| direction & 1 == 0)
            .map(|r| (r, direction == 2))
    }

    pub(crate) fn tangent(&self) -> f64 {
        let value = libm::tan(self.radians);
        if self.quadrant & 1 == 0 {
            value
        } else {
            -1.0 / value
        }
    }
}
