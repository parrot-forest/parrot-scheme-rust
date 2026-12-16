use crate::num_bigint_ext::BigUintExt;
use crate::{Error, Result};
use core::task::Poll;

// Match the native word representation of the pinned num-bigint dependency.
#[cfg(target_pointer_width = "64")]
type NativeWord = u64;
#[cfg(not(target_pointer_width = "64"))]
type NativeWord = u32;

/// Decode a two's-complement or unsigned field using the native magnitude words.
/// A field that fits in one word uses the inline representation, including
/// arbitrarily long zero or sign extension.
pub(crate) fn binary_field(
    bytes: &[u8],
    little: bool,
    signed: bool,
    max_significant_bytes: usize,
) -> Result<num_bigint::BigInt> {
    use num_bigint::{BigInt, BigUint, Sign};

    let byte = |i: usize| bytes[if little { i } else { bytes.len() - 1 - i }];
    let negative = signed && !bytes.is_empty() && byte(bytes.len() - 1) >= 0x80;
    let extension = if negative { 0xff } else { 0 };
    let mut len = bytes.len();
    while len > 0 && byte(len - 1) == extension {
        len -= 1;
    }
    if len > max_significant_bytes {
        return Err(Error::try_message(
            crate::ErrorKind::Restriction,
            "Exact number size limit exceeded",
        ));
    }
    // The extra sign byte absorbs the carry for inputs such as ff 00 00.
    if negative && len < bytes.len() {
        len += 1;
    }

    let mut carry = negative;
    let word_bytes = size_of::<NativeWord>();
    let mut words = (0..len).step_by(word_bytes).map(|start| {
        let mut word = 0;
        for i in start..(start + word_bytes).min(len) {
            let mut digit = byte(i);
            if negative {
                (digit, carry) = (!digit).overflowing_add(u8::from(carry));
            }
            word |= NativeWord::from(digit) << (8 * (i - start));
        }
        word
    });
    let magnitude = if len <= word_bytes {
        BigUint::from(words.next().unwrap_or(0))
    } else {
        let mut raw = alloc::vec::Vec::new();
        raw.try_reserve_exact(len.div_ceil(word_bytes))
            .map_err(|_| Error::allocation_failed("Integer field storage allocation failed"))?;
        raw.extend(words);
        BigUint::from_native_words(raw)
    };
    Ok(BigInt::from_biguint(
        if negative { Sign::Minus } else { Sign::Plus },
        magnitude,
    ))
}

#[derive(Default)]
pub(crate) struct PackedInteger {
    words: alloc::vec::Vec<NativeWord>,
    word_index: usize,
    tail: NativeWord,
    tail_bits: u32,
}

impl PackedInteger {
    fn append_word(&mut self) -> Result<()> {
        // Keep the magnitude normalized as we walk from low to high bits.
        if self.tail != 0 {
            let needed = self.word_index + 1 - self.words.len();
            self.words
                .try_reserve(needed)
                .map_err(|_| Error::allocation_failed("Exact number storage allocation failed"))?;
            self.words.resize(self.word_index, 0);
            self.words.push(self.tail);
        }
        self.word_index += 1;
        self.tail = 0;
        Ok(())
    }

    fn read(
        &mut self,
        digits: &[u8],
        width: u32,
        remaining: &mut usize,
    ) -> Result<Poll<num_bigint::BigUint>> {
        let start = remaining.saturating_sub(256);
        for &byte in digits[start..*remaining].iter().rev() {
            let digit = char::from(byte)
                .to_digit(16)
                .expect("validated integer digit") as NativeWord;
            self.tail |= digit << self.tail_bits;
            self.tail_bits += width;
            if self.tail_bits >= NativeWord::BITS {
                self.append_word()?;
                self.tail_bits -= NativeWord::BITS;
                self.tail = digit >> (width - self.tail_bits);
            }
        }
        *remaining = start;
        if start != 0 {
            return Ok(Poll::Pending);
        }
        self.append_word()?;
        Ok(Poll::Ready(num_bigint::BigUint::from_native_words(
            core::mem::take(&mut self.words),
        )))
    }
}

pub(crate) enum IntegerDigits {
    Decimal {
        offset: usize,
        magnitude: num_bigint::BigUint,
    },
    Packed {
        remaining: usize,
        width: u32,
        magnitude: PackedInteger,
    },
}

impl IntegerDigits {
    pub(crate) fn new(len: usize, radix: u32) -> Self {
        let width = u32::BITS - (radix - 1).leading_zeros();
        if radix == 10 {
            Self::Decimal {
                offset: 0,
                magnitude: num_bigint::BigUint::ZERO,
            }
        } else {
            Self::Packed {
                remaining: len,
                width,
                magnitude: PackedInteger::default(),
            }
        }
    }

    pub(crate) fn read(&mut self, digits: &[u8]) -> Result<Poll<num_bigint::BigUint>> {
        match self {
            IntegerDigits::Packed {
                remaining,
                width,
                magnitude,
            } => magnitude.read(digits, *width, remaining),
            IntegerDigits::Decimal { offset, magnitude } => {
                read_decimal(digits.len(), |i| digits[i], offset, magnitude)
            }
        }
    }
}

pub(crate) fn read_decimal(
    len: usize,
    digit: impl Fn(usize) -> u8,
    offset: &mut usize,
    magnitude: &mut num_bigint::BigUint,
) -> Result<Poll<num_bigint::BigUint>> {
    // One step accepts at most 216 decimal digits and about 2048 limb visits,
    // with one whole multiply-add for magnitudes wider than that limit.
    let mut work = 0;
    for _ in 0..24 {
        let end = (*offset + 9).min(len);
        let mut addend = 0;
        for i in *offset..end {
            addend = addend * 10 + u32::from(digit(i) - b'0');
        }
        let factor = 10u32.pow((end - *offset) as u32);
        work += magnitude.bits().div_ceil(32);
        *magnitude = core::mem::take(magnitude)
            .try_mul_add_u32(factor, addend)
            .map_err(|_| Error::allocation_failed("Exact number storage allocation failed"))?;
        *offset = end;
        if end == len {
            return Ok(Poll::Ready(core::mem::take(magnitude)));
        }
        if work >= 2048 {
            break;
        }
    }
    Ok(Poll::Pending)
}
