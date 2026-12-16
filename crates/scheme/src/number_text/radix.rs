use crate::heap::{Object, Value};
use crate::{Number, Result, Vm};
use alloc::vec::Vec;
use num_bigint::{BigInt, BigUint, Sign};
use num_rational::BigRational;

/// Print exact components directly into the final Scheme string, most significant digit first.
pub(crate) struct RadixText {
    pub(crate) source: Value,
    digit_bits: u32,
    component: usize,
    digits_left: u64,
    output: Vec<char>,
}

pub(super) struct Component<'a> {
    pub(super) prefix: Option<char>,
    pub(super) integer: &'a BigInt,
}

pub(super) fn components(number: &Number) -> Option<[Option<Component<'_>>; 4]> {
    let (real, imaginary) = match number {
        Number::Exact(real) => (real, None),
        Number::Complex(pair) => match (&pair.0, &pair.1) {
            (Number::Exact(real), Number::Exact(imaginary)) => (real, Some(imaginary)),
            _ => return None,
        },
        Number::Inexact(_) => return None,
    };
    fn denominator(value: &BigRational) -> Option<Component<'_>> {
        (!value.is_integer()).then(|| Component {
            prefix: Some('/'),
            integer: value.denom(),
        })
    }
    Some([
        Some(Component {
            prefix: None,
            integer: real.numer(),
        }),
        denominator(real),
        imaginary.map(|value| Component {
            prefix: (value.numer().sign() != Sign::Minus).then_some('+'),
            integer: value.numer(),
        }),
        imaginary.and_then(denominator),
    ])
}

// num-bigint's native-width digit iterator forwards nth to the underlying slice.
#[cfg(target_pointer_width = "64")]
fn limb(value: &BigUint, index: usize) -> usize {
    value.iter_u64_digits().nth(index).unwrap_or(0) as usize
}
#[cfg(not(target_pointer_width = "64"))]
fn limb(value: &BigUint, index: usize) -> usize {
    value.iter_u32_digits().nth(index).unwrap_or(0) as usize
}

fn append_digits<const WIDTH: u32>(
    out: &mut Vec<char>,
    value: &BigUint,
    range: core::ops::Range<u64>,
) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for position in range.rev() {
        let low = position * u64::from(WIDTH);
        let index = (low / u64::from(usize::BITS)) as usize;
        let shift = (low % u64::from(usize::BITS)) as u32;
        let mut digit = limb(value, index) >> shift;
        // An octal digit can straddle two native limbs.
        if WIDTH == 3 && shift + WIDTH > usize::BITS {
            digit |= limb(value, index + 1) << (usize::BITS - shift);
        }
        out.push(char::from(DIGITS[digit & ((1 << WIDTH) - 1)]));
    }
}

impl RadixText {
    pub(crate) fn for_wide_exact(
        source: &Value,
        number: &Number,
        radix: u32,
    ) -> Result<Option<Self>> {
        let Some(parts) = components(number) else {
            return Ok(None);
        };
        if !parts
            .iter()
            .flatten()
            .any(|part| part.integer.bits() > 4096)
        {
            return Ok(None);
        }
        debug_assert!(matches!(radix, 2 | 8 | 16));
        let digit_bits = radix.trailing_zeros();
        let mut length = usize::from(parts[2].is_some()); // trailing i
        for part in parts.iter().flatten() {
            let digits = part.integer.bits().div_ceil(u64::from(digit_bits)).max(1);
            let prefix = usize::from(part.prefix.is_some())
                + usize::from(part.integer.sign() == Sign::Minus);
            length = length
                .checked_add(prefix)
                .and_then(|n| n.checked_add(usize::try_from(digits).ok()?))
                .ok_or_else(super::allocation)?;
        }
        let mut output = Vec::new();
        output
            .try_reserve_exact(length)
            .map_err(|_| super::allocation())?;
        Ok(Some(Self {
            source: source.clone(),
            digit_bits,
            component: 0,
            digits_left: 0,
            output,
        }))
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        const SLICE_DIGITS: u64 = 1024;
        vm.charge_work(0)?;
        let parts = components(vm.number_ref(&self.source)?).expect("immutable exact number");
        let complex = parts[2].is_some();
        let mut room = SLICE_DIGITS;
        while self.component < parts.len() && room != 0 {
            let Some(part) = &parts[self.component] else {
                self.component += 1;
                continue;
            };
            let magnitude = part.integer.magnitude();
            let width = u64::from(self.digit_bits);
            if self.digits_left == 0 {
                if let Some(prefix) = part.prefix {
                    self.output.push(prefix);
                }
                if part.integer.sign() == Sign::Minus {
                    self.output.push('-');
                }
                self.digits_left = magnitude.bits().div_ceil(width).max(1);
            }
            let count = room.min(self.digits_left);
            let stop = self.digits_left - count;
            let range = stop..self.digits_left;
            match self.digit_bits {
                1 => append_digits::<1>(&mut self.output, magnitude, range),
                3 => append_digits::<3>(&mut self.output, magnitude, range),
                4 => append_digits::<4>(&mut self.output, magnitude, range),
                _ => unreachable!("power-of-two radix"),
            }
            self.digits_left = stop;
            room -= count;
            if stop == 0 {
                self.component += 1;
            }
        }
        if self.component < parts.len() {
            return Ok(None);
        }
        if complex {
            self.output.push('i');
        }
        vm.heap
            .alloc(Object::String(core::mem::take(&mut self.output), true))
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, RunState};
    use alloc::{format, string::String};
    use num_traits::One;

    fn rational_text(value: &BigRational, radix: u32) -> String {
        let mut text = value.numer().to_str_radix(radix);
        if !value.is_integer() {
            text.push('/');
            text.push_str(&value.denom().to_str_radix(radix));
        }
        text
    }

    #[test]
    fn wide_exact_radices_yield_retain_temporary_operands_and_preserve_digits() {
        let high = (BigInt::one() << 6150usize) + (BigInt::one() << 3073usize) + 11u8;
        let denominator = (BigInt::one() << 5001usize) - 1u8;
        let integer = BigRational::from_integer(high.clone());
        let real = BigRational::new(-&high, denominator.clone());
        let fraction = BigRational::new(1.into(), denominator);
        let mut vm = Vm::default();
        vm.eval("(define output 'old)").unwrap();
        for (re, im) in [
            (&integer, None),
            (&real, None),
            (&fraction, None),
            (&fraction, Some(&integer)),
            (&integer, Some(&real)),
        ] {
            let spelling = |radix| {
                let mut text = rational_text(re, radix);
                if let Some(im) = im {
                    if im.numer().sign() != Sign::Minus {
                        text.push('+');
                    }
                    text.push_str(&rational_text(im, radix));
                    text.push('i');
                }
                text
            };
            for radix in [2, 8, 16] {
                let expected = spelling(radix);
                vm.eval("(set! output 'old)").unwrap();
                let call = format!(
                    "(set! output (number->string (* 1 #x{}) {radix}))",
                    spelling(16)
                );
                vm.start(&call).unwrap();
                let mut resumed = 0;
                loop {
                    if matches!(
                        vm.native_work,
                        Some(crate::native_work::PendingWork::RadixText(_))
                    ) {
                        resumed += 1;
                        vm.try_collect_garbage().unwrap();
                        if resumed == 2 {
                            break;
                        }
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                assert_eq!(vm.eval("output").unwrap().values, ["old"]);
                vm.start(&call).unwrap();
                let mut slices = 0;
                loop {
                    if matches!(
                        vm.native_work,
                        Some(crate::native_work::PendingWork::RadixText(_))
                    ) {
                        slices += 1;
                        vm.try_collect_garbage().unwrap();
                    }
                    if let RunState::Complete(_) = vm.run_slice(1).unwrap() {
                        break;
                    }
                }
                assert!(slices >= expected.len().saturating_sub(7).div_ceil(1024));
                assert_eq!(
                    vm.eval("output").unwrap().values,
                    [format!("\"{expected}\"")]
                );
            }
        }
    }

    #[test]
    fn wide_threshold_radix_and_chunk_edges_match_bigint() {
        for bits in [4095usize, 4096, 4097, 8191, 8192, 8193] {
            for radix in [2u32, 8, 16] {
                let value = (BigInt::one() << (bits - 1)) + (BigInt::one() << 33usize) - 1u8;
                let number = Number::Exact(BigRational::from_integer(value.clone()));
                let mut vm = Vm::default();
                let source = vm.num(number).unwrap();
                let work =
                    RadixText::for_wide_exact(&source, vm.number_ref(&source).unwrap(), radix)
                        .unwrap();
                assert_eq!(work.is_some(), bits > 4096);
                if let Some(mut work) = work {
                    let result = loop {
                        if let Some(value) = work.advance(&mut vm).unwrap() {
                            break value;
                        }
                    };
                    let Object::String(chars, _) = vm.heap.get(&result).unwrap() else {
                        panic!("expected string")
                    };
                    assert_eq!(chars.iter().collect::<String>(), value.to_str_radix(radix));
                }
            }
        }
    }
}
