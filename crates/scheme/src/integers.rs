use crate::{Error, ErrorKind, Number, Result, heap::Value, primitives::Action, vm::Vm};
use alloc::vec::Vec;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

pub(crate) const NAMES: &[&str] = &[
    "fixnum?",
    "fixnum-width",
    "least-fixnum",
    "greatest-fixnum",
    "fx=?",
    "fx<?",
    "fx>?",
    "fx<=?",
    "fx>=?",
    "fxzero?",
    "fxpositive?",
    "fxnegative?",
    "fxodd?",
    "fxeven?",
    "fxmin",
    "fxmax",
    "fx+",
    "fx-",
    "fx*",
    "fxdiv",
    "fxmod",
    "fxdiv0",
    "fxmod0",
    "fxdiv-and-mod",
    "fxdiv0-and-mod0",
    "fx+/carry",
    "fx-/carry",
    "fx*/carry",
    "fxnot",
    "fxand",
    "fxior",
    "fxxor",
    "fxif",
    "fxbit-count",
    "fxlength",
    "fxfirst-bit-set",
    "fxbit-set?",
    "fxcopy-bit",
    "fxbit-field",
    "fxcopy-bit-field",
    "fxrotate-bit-field",
    "fxreverse-bit-field",
    "fxarithmetic-shift",
    "fxarithmetic-shift-left",
    "fxarithmetic-shift-right",
    "bitwise-not",
    "bitwise-and",
    "bitwise-ior",
    "bitwise-xor",
    "bitwise-if",
    "bitwise-bit-count",
    "bitwise-length",
    "bitwise-first-bit-set",
    "bitwise-bit-set?",
    "bitwise-copy-bit",
    "bitwise-bit-field",
    "bitwise-copy-bit-field",
    "bitwise-rotate-bit-field",
    "bitwise-reverse-bit-field",
    "bitwise-arithmetic-shift",
    "bitwise-arithmetic-shift-left",
    "bitwise-arithmetic-shift-right",
    "exact-integer-sqrt",
];
const LEAST: i128 = -(1i128 << 60);
const GREATEST: i128 = (1i128 << 60) - 1;
fn error(kind: ErrorKind, message: &str) -> Error {
    Error::try_message(kind, message)
}
fn arity(args: &[Value], min: usize, max: usize) -> Result<()> {
    if (min..=max).contains(&args.len()) {
        Ok(())
    } else {
        Err(error(
            ErrorKind::Arity,
            "Integer operation argument count mismatch",
        ))
    }
}
fn fixnum(n: &BigInt) -> bool {
    n.to_i128().is_some_and(|n| (LEAST..=GREATEST).contains(&n))
}

fn fold_fixnums(vm: &mut Vm, op: &str, args: &[Value]) -> Result<Action> {
    let mut matches = true;
    let mut previous = None;
    let mut folded = if op == "and" { -1 } else { 0 };
    for chunk in args.chunks(16) {
        vm.charge_work((chunk.len() / 16) as u64)?;
        for arg in chunk {
            let n = vm
                .number_optional(arg)
                .and_then(|n| match n {
                    Number::Exact(r) if r.is_integer() => r.numer().to_i64(),
                    _ => None,
                })
                .filter(|&n| (LEAST..=GREATEST).contains(&i128::from(n)))
                .ok_or_else(|| error(ErrorKind::Assertion, "Expected fixnum"))?;
            match op {
                "and" => folded &= n,
                "ior" => folded |= n,
                "xor" => folded ^= n,
                "min" => folded = if previous.is_none() { n } else { folded.min(n) },
                "max" => folded = if previous.is_none() { n } else { folded.max(n) },
                relation => {
                    if let Some(last) = previous {
                        matches &= match relation {
                            "=?" => last == n,
                            "<?" => last < n,
                            ">?" => last > n,
                            "<=?" => last <= n,
                            ">=?" => last >= n,
                            _ => unreachable!("validated fixnum relation"),
                        };
                    }
                }
            }
            previous = Some(n);
        }
    }
    let value = if op.ends_with('?') {
        Value::Boolean(matches)
    } else {
        vm.num(Number::integer(folded))?
    };
    Action::return_values([value])
}
fn bounded(n: BigInt, fixed: bool) -> Result<BigInt> {
    if fixed && !fixnum(&n) {
        Err(error(
            ErrorKind::Unsupported,
            "Fixnum result outside supported range",
        ))
    } else {
        Ok(n)
    }
}
fn wrapped(n: BigInt) -> BigInt {
    let modulus = BigInt::one() << 61usize;
    let bits = n & (&modulus - 1);
    if bits >= BigInt::from(1i128 << 60) {
        bits - modulus
    } else {
        bits
    }
}
fn index(n: &BigInt, fixed: bool, limit: u64) -> Result<usize> {
    if n.is_negative() {
        return Err(error(
            ErrorKind::Assertion,
            "Expected nonnegative bit index",
        ));
    }
    if fixed && n >= &BigInt::from(61) {
        return Err(error(
            ErrorKind::Assertion,
            "Fixnum bit index outside width",
        ));
    }
    n.to_usize()
        .filter(|i| (*i as u64) <= limit.min(65536))
        .ok_or_else(|| error(ErrorKind::Resource, "Bit index limit exceeded"))
}
pub(crate) fn bit_length(n: &BigInt) -> u64 {
    let bits = n.bits();
    bits - u64::from(n.is_negative() && n.trailing_zeros() == Some(bits - 1))
}
fn nonnegative_index(n: &BigInt) -> Result<()> {
    if n.is_negative() {
        Err(error(
            ErrorKind::Assertion,
            "Expected nonnegative bit index",
        ))
    } else {
        Ok(())
    }
}
fn bounded_index(vm: &Vm, n: &BigInt, limit: u64) -> Result<usize> {
    let bits = n.to_usize().filter(|&i| i as u64 <= limit).ok_or_else(|| {
        error(
            ErrorKind::Restriction,
            "Bit operation exceeds exact number limit",
        )
    })?;
    bit_storage(vm, bits as u64)?;
    Ok(bits)
}
fn bit_storage(vm: &Vm, bits: u64) -> Result<()> {
    let words = 1 + bits / 32;
    crate::runtime_costs::reserve(vm, 4 * words, 64 + 16 * words)
}

fn high_bits(n: &BigInt, start: &BigInt) -> BigInt {
    if start >= &BigInt::from(bit_length(n)) {
        BigInt::from(if n.is_negative() { -1 } else { 0 })
    } else {
        n >> start.to_usize().expect("index below stored integer width")
    }
}
fn low_bits(vm: &Vm, n: BigInt, width: &BigInt, limit: u64) -> Result<BigInt> {
    if !n.is_negative() && width >= &BigInt::from(n.bits()) {
        return Ok(n);
    }
    Ok(n & ((BigInt::one() << bounded_index(vm, width, limit)?) - 1))
}
fn copy_field(
    vm: &Vm,
    n: &BigInt,
    start: &BigInt,
    width: &BigInt,
    from: BigInt,
    limit: u64,
) -> Result<BigInt> {
    let changed = low_bits(vm, high_bits(n, start) ^ from, width, limit)?;
    if changed.is_zero() {
        Ok(n.clone())
    } else {
        Ok(n ^ (changed << bounded_index(vm, start, limit)?))
    }
}
fn integer_result(vm: &mut Vm, n: BigInt) -> Result<Action> {
    Action::return_values([result(vm, n, false)?])
}

pub(crate) struct ReverseField {
    original: BigInt,
    start: BigInt,
    field_width: BigInt,
    bits: BigInt,
    reversed: BigInt,
    width: usize,
    next: usize,
}

pub(crate) struct BitCount {
    input: BigInt,
    next: usize,
    ones: u64,
    borrow: bool,
}

impl BitCount {
    const CHUNK_BITS: u64 = 1024;

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        // num-bigint's native digit iterator can seek directly to the saved word.
        let digits = native_digits(&self.input);
        let word_bits = WORD_BITS;
        let length = digits.len();
        let take = (length - self.next).min(Self::CHUNK_BITS as usize / word_bits);
        let bits = self.input.bits();
        if bits > Self::CHUNK_BITS {
            let remaining = bits - self.next as u64 * word_bits as u64;
            vm.charge_work(remaining.min(Self::CHUNK_BITS).div_ceil(32))?;
        }
        for digit in digits.skip(self.next).take(take) {
            // For -m, R6RS returns the complement of popcount(m - 1).
            if self.borrow && digit == 0 {
                self.ones += word_bits as u64;
            } else {
                self.ones += (digit - u64::from(self.borrow)).count_ones() as u64;
                self.borrow = false;
            }
        }
        self.next += take;
        if self.next < length {
            return Ok(None);
        }
        let count = BigInt::from(self.ones);
        let signed = if self.input.is_negative() {
            !count
        } else {
            count
        };
        Ok(Some(Number::Exact(BigRational::from_integer(signed))))
    }
}

#[cfg(target_pointer_width = "64")]
const WORD_BITS: usize = 64;
#[cfg(not(target_pointer_width = "64"))]
const WORD_BITS: usize = 32;

// The iterator for the native digit size supports constant-time nth on its slice.
fn native_digits(input: &BigInt) -> impl ExactSizeIterator<Item = u64> + '_ {
    #[cfg(target_pointer_width = "64")]
    {
        input.iter_u64_digits()
    }
    #[cfg(not(target_pointer_width = "64"))]
    {
        input.iter_u32_digits().map(u64::from)
    }
}

pub(crate) struct FirstBit {
    operand: crate::Root,
    next_word: usize,
    negative_length: bool,
}

impl FirstBit {
    pub(crate) fn name(&self) -> &'static str {
        if self.negative_length {
            "bitwise-length"
        } else {
            "bitwise-first-bit-set"
        }
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        let value = vm.roots.get(&self.operand)?;
        let input = vm.number_ref(&value)?.integer_ref()?;
        let digits = native_digits(input);
        let take = (digits.len() - self.next_word).min(1024 / WORD_BITS);
        vm.charge_work((take * WORD_BITS).div_ceil(32) as u64)?;
        for (i, digit) in digits.skip(self.next_word).take(take).enumerate() {
            if digit != 0 {
                let first = (self.next_word + i) as u64 * WORD_BITS as u64
                    + u64::from(digit.trailing_zeros());
                // For -m, integer-length is bits(m)-1 exactly when m is a power of two.
                let result = if self.negative_length {
                    input.bits() - u64::from(first == input.bits() - 1)
                } else {
                    first
                };
                return Ok(Some(Number::Exact(BigRational::from_integer(
                    result.into(),
                ))));
            }
        }
        self.next_word += take;
        Ok(None)
    }
}

impl ReverseField {
    const CHUNK: usize = 64;

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        let stop = (self.next + Self::CHUNK).min(self.width);
        for i in self.next..stop {
            vm.charge_work(1)?;
            if self.bits.bit(i as u64) {
                self.reversed.set_bit((self.width - 1 - i) as u64, true);
            }
        }
        self.next = stop;
        if stop < self.width {
            return Ok(None);
        }
        let reversed = core::mem::take(&mut self.reversed);
        let result = copy_field(
            vm,
            &self.original,
            &self.start,
            &self.field_width,
            if self.original.is_negative() {
                !reversed
            } else {
                reversed
            },
            vm.limits.exact_bits(),
        )?;
        Ok(Some(Number::Exact(BigRational::from_integer(result))))
    }
}

// Unbounded indices are classified before converting them to allocation sizes.
fn unbounded_bits(vm: &mut Vm, op: &str, ns: Vec<BigInt>, limit: u64) -> Result<Action> {
    nonnegative_index(&ns[1])?;
    let n = &ns[0];
    if op == "copy-bit" {
        if ns[2] != BigInt::zero() && ns[2] != BigInt::one() {
            return Err(error(ErrorKind::Assertion, "Expected bit zero or one"));
        }
        let previous = high_bits(n, &ns[1]).bit(0);
        if previous != ns[2].is_zero() {
            return integer_result(vm, n.clone());
        }
        let mut out = n.clone();
        out.set_bit(bounded_index(vm, &ns[1], limit)? as u64, !ns[2].is_zero());
        return integer_result(vm, out);
    }
    nonnegative_index(&ns[2])?;
    let start = &ns[1];
    let width = &ns[2] - start;
    if width.is_negative() {
        return Err(error(ErrorKind::Assertion, "Invalid bit field"));
    }
    if op == "bit-field" {
        return integer_result(vm, low_bits(vm, high_bits(n, start), &width, limit)?);
    }
    if op == "copy-bit-field" {
        return integer_result(vm, copy_field(vm, n, start, &width, ns[3].clone(), limit)?);
    }
    if op == "rotate-bit-field" {
        nonnegative_index(&ns[3])?;
    }
    if width.is_zero() {
        return integer_result(vm, n.clone());
    }
    // A permutation commutes with complement. Only store differences from the sign bit.
    let upper = high_bits(n, start);
    let bits = low_bits(
        vm,
        if n.is_negative() { !upper } else { upper },
        &width,
        limit,
    )?;
    if bits.is_zero() {
        return integer_result(vm, n.clone());
    }
    if op == "rotate-bit-field" {
        let count = &ns[3] % &width;
        if count.is_zero() {
            return integer_result(vm, n.clone());
        }
        let split = &width - &count;
        let wrapped = high_bits(&bits, &split);
        let unwrapped = low_bits(vm, bits, &split, limit)?;
        let permuted = if unwrapped.is_zero() {
            wrapped
        } else {
            wrapped | (unwrapped << bounded_index(vm, &count, limit)?)
        };
        let updated = if n.is_negative() { !permuted } else { permuted };
        return integer_result(vm, copy_field(vm, n, start, &width, updated, limit)?);
    }
    let first = bits.trailing_zeros().expect("nonzero field");
    let size = bounded_index(vm, &(&width - BigInt::from(first)), limit)?;
    let mut args = ns.into_iter();
    let mut work = ReverseField {
        original: args.next().expect("validated integer arity"),
        start: args.next().expect("validated integer arity"),
        reversed: BigInt::zero(),
        field_width: width,
        bits: bits >> first,
        width: size,
        next: 0,
    };
    if size <= ReverseField::CHUNK {
        let result = work.advance(vm)?.expect("short field fits one step");
        return Action::return_values([vm.num(result)?]);
    }
    crate::numeric::run_work(vm, crate::native_work::NativeWork::ReverseField(work))
}
fn result(vm: &mut Vm, n: BigInt, fixed: bool) -> Result<Value> {
    vm.num(Number::Exact(BigRational::from_integer(bounded(n, fixed)?)))
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &args)
}

mod fallible_fold;

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
    let fixed = name.starts_with("fx");
    if matches!(name, "fixnum-width" | "least-fixnum" | "greatest-fixnum") {
        arity(args, 0, 0)?;
        return Action::return_values([result(
            vm,
            BigInt::from(match name {
                "fixnum-width" => 61,
                "least-fixnum" => LEAST,
                _ => GREATEST,
            }),
            false,
        )?]);
    }
    if name == "fixnum?" {
        arity(args, 1, 1)?;
        return Action::return_values([Value::Boolean(vm.number_optional(&args[0]).is_some_and(
            |n| matches!(n, Number::Exact(r) if r.is_integer() && fixnum(r.numer())),
        ))]);
    }
    let op = if fixed {
        &name[2..]
    } else {
        name.strip_prefix("bitwise-").unwrap_or(name)
    };
    let (min, max) = match op {
        "and" | "ior" | "xor" => (0, usize::MAX),
        "=?" | "<?" | ">?" | "<=?" | ">=?" => (2, usize::MAX),
        "min" | "max" => (1, usize::MAX),
        "-" => (1, 2),
        "not" | "zero?" | "positive?" | "negative?" | "odd?" | "even?" | "bit-count" | "length"
        | "first-bit-set" | "exact-integer-sqrt" => (1, 1),
        "if" | "copy-bit" | "bit-field" | "reverse-bit-field" | "+/carry" | "-/carry"
        | "*/carry" => (3, 3),
        "copy-bit-field" | "rotate-bit-field" => (4, 4),
        _ => (2, 2),
    };
    arity(args, min, max)?;
    if !fixed && matches!(op, "first-bit-set" | "length") {
        let input = vm.number_ref(&args[0])?.integer_ref()?;
        let negative_length = op == "length" && input.is_negative();
        if input.bits() > 1024 && (op == "first-bit-set" || negative_length) {
            let work = FirstBit {
                operand: vm.roots.keep(args[0].clone())?,
                next_word: 0,
                negative_length,
            };
            return crate::numeric::run_work(vm, crate::native_work::NativeWork::FirstBit(work));
        }
        let answer = if op == "length" {
            BigInt::from(bit_length(input))
        } else {
            input
                .trailing_zeros()
                .map_or_else(|| BigInt::from(-1), BigInt::from)
        };
        return integer_result(vm, answer);
    }
    if fixed && max == usize::MAX {
        return fold_fixnums(vm, op, args);
    }
    let mut ns = crate::numeric::collect_operands(vm, args, |vm, v| {
        let n = vm.number(v).and_then(|n| n.as_integer());
        if fixed {
            n.map_err(|e| e.parameter_error(|| error(ErrorKind::Assertion, "Expected fixnum")))
                .and_then(|n| {
                    if fixnum(&n) {
                        Ok(n)
                    } else {
                        Err(error(ErrorKind::Assertion, "Expected fixnum"))
                    }
                })
        } else {
            n
        }
    })?;
    let outcome = call_operands(vm, op, &mut ns, fixed);
    crate::numeric::operands::Operand::retain(vm, ns);
    outcome
}

fn call_operands(vm: &mut Vm, op: &str, ns: &mut Vec<BigInt>, fixed: bool) -> Result<Action> {
    if op == "bit-set?" {
        nonnegative_index(&ns[1])?;
        return Action::return_values([Value::Boolean(high_bits(&ns[0], &ns[1]).bit(0))]);
    }
    if !fixed
        && matches!(
            op,
            "copy-bit" | "bit-field" | "copy-bit-field" | "rotate-bit-field" | "reverse-bit-field"
        )
    {
        return unbounded_bits(vm, op, core::mem::take(ns), vm.limits.exact_bits());
    }
    let boolean = match op {
        "zero?" => Some(ns[0].is_zero()),
        "positive?" => Some(ns[0].is_positive()),
        "negative?" => Some(ns[0].is_negative()),
        "odd?" => Some(ns[0].bit(0)),
        "even?" => Some(!ns[0].bit(0)),
        _ => None,
    };
    if let Some(b) = boolean {
        return Action::return_values([Value::Boolean(b)]);
    }
    if op == "bit-count" {
        let input = core::mem::take(ns)
            .into_iter()
            .next()
            .expect("arity checked");
        let mut work = BitCount {
            borrow: input.is_negative(),
            input,
            next: 0,
            ones: 0,
        };
        if work.input.bits() <= BitCount::CHUNK_BITS {
            let count = work.advance(vm)?.expect("one digit block");
            return Action::return_values([vm.num(count)?]);
        }
        return crate::numeric::run_work(vm, crate::native_work::NativeWork::BitCount(work));
    }
    let n = match op {
        "+" => &ns[0] + &ns[1],
        "-" => {
            if ns.len() == 1 {
                -&ns[0]
            } else {
                &ns[0] - &ns[1]
            }
        }
        "*" => &ns[0] * &ns[1],
        "div" | "mod" | "div0" | "mod0" | "div-and-mod" | "div0-and-mod0" => {
            let a = &ns[0];
            let b = &ns[1];
            if b.is_zero() {
                return Err(error(ErrorKind::Assertion, "Integer division by zero"));
            }
            let mut q = a / b;
            let mut r = a - b * &q;
            if r.is_negative() {
                r += b.abs();
                q -= b.signum();
            }
            if op.contains('0') && (&r << 1usize) >= b.abs() {
                r -= b.abs();
                q += b.signum();
            }
            if op.ends_with("and-mod") || op.ends_with("and-mod0") {
                return Action::return_values([result(vm, q, true)?, result(vm, r, true)?]);
            }
            if op.starts_with("div") { q } else { r }
        }
        "+/carry" | "-/carry" | "*/carry" => {
            let total = match op {
                "+/carry" => &ns[0] + &ns[1] + &ns[2],
                "-/carry" => &ns[0] - &ns[1] - &ns[2],
                _ => &ns[0] * &ns[1] + &ns[2],
            };
            let low = wrapped(total.clone());
            let high = (total - &low) / (BigInt::one() << 61usize);
            return Action::return_values([result(vm, low, true)?, result(vm, high, true)?]);
        }
        "not" => !&ns[0],
        "and" | "ior" | "xor" => fallible_fold::fold(vm, op, ns)?,
        "if" => (&ns[0] & &ns[1]) | (!&ns[0] & &ns[2]),
        "length" => BigInt::from(bit_length(&ns[0])),
        "first-bit-set" => ns[0]
            .trailing_zeros()
            .map(BigInt::from)
            .unwrap_or_else(|| BigInt::from(-1)),
        "copy-bit" => {
            let position = index(&ns[1], fixed, vm.limits.exact_bits())?;
            if fixed && position == 60 {
                return Err(error(
                    ErrorKind::Assertion,
                    "Cannot copy into fixnum sign bit",
                ));
            }
            if ns[2] != BigInt::zero() && ns[2] != BigInt::one() {
                return Err(error(ErrorKind::Assertion, "Expected bit zero or one"));
            }
            let mut n = ns[0].clone();
            n.set_bit(position as u64, !ns[2].is_zero());
            if fixed { wrapped(n) } else { n }
        }
        "bit-field" | "copy-bit-field" | "rotate-bit-field" | "reverse-bit-field" => {
            let start = index(&ns[1], fixed, vm.limits.exact_bits())?;
            let end = index(&ns[2], fixed, vm.limits.exact_bits())?;
            let width = end
                .checked_sub(start)
                .ok_or_else(|| error(ErrorKind::Assertion, "Invalid bit field"))?;
            let mask = (BigInt::one() << width) - 1;
            let mut bits = (&ns[0] >> start) & &mask;
            if op == "bit-field" {
                bits
            } else {
                if op == "copy-bit-field" {
                    bits = &ns[3] & &mask;
                } else if op == "rotate-bit-field" {
                    let mut count = index(&ns[3], fixed, vm.limits.exact_bits())?;
                    if fixed && count > width {
                        return Err(error(ErrorKind::Assertion, "Rotation exceeds field width"));
                    }
                    if width > 0 {
                        count %= width;
                        bits = ((&bits << count) | (&bits >> (width - count))) & &mask;
                    }
                } else {
                    let mut reverse = BigInt::zero();
                    for i in 0..width {
                        vm.charge_work(1)?;
                        if bits.bit(i as u64) {
                            reverse.set_bit((width - 1 - i) as u64, true);
                        }
                    }
                    bits = reverse;
                }
                let n = (&ns[0] & !(&mask << start)) | (bits << start);
                if fixed { wrapped(n) } else { n }
            }
        }
        "arithmetic-shift" | "arithmetic-shift-left" | "arithmetic-shift-right" => {
            if op != "arithmetic-shift" && ns[1].is_negative() {
                return Err(error(ErrorKind::Assertion, "Expected nonnegative shift"));
            }
            if fixed && ns[1].abs() >= BigInt::from(61) {
                return Err(error(ErrorKind::Assertion, "Fixnum shift outside width"));
            }
            let shift = if op.ends_with("right") {
                -&ns[1]
            } else {
                ns[1].clone()
            };
            if shift.is_negative() && -&shift >= BigInt::from(bit_length(&ns[0])) {
                BigInt::from(if ns[0].is_negative() { -1 } else { 0 })
            } else if ns[0].is_zero() {
                BigInt::zero()
            } else {
                let width = bit_length(&ns[0]);
                let result_bits = &shift + BigInt::from(width);
                if result_bits > BigInt::from(vm.limits.exact_bits()) {
                    return Err(error(
                        ErrorKind::Restriction,
                        "Shift exceeds exact number range",
                    ));
                }
                let amount = shift.abs().to_usize().ok_or_else(|| {
                    error(ErrorKind::Restriction, "Shift exceeds exact number range")
                })?;
                if !fixed {
                    bit_storage(vm, result_bits.to_u64().expect("nonnegative bounded width"))?;
                }
                if shift.is_negative() {
                    &ns[0] >> amount
                } else {
                    &ns[0] << amount
                }
            }
        }
        "exact-integer-sqrt" => {
            if ns[0].is_negative() {
                return Err(error(
                    ErrorKind::Assertion,
                    "Expected nonnegative exact integer",
                ));
            }
            let root = ns[0].sqrt();
            let remainder = &ns[0] - &root * &root;
            return Action::return_values([
                result(vm, root, false)?,
                result(vm, remainder, false)?,
            ]);
        }
        _ => return Err(error(ErrorKind::Unsupported, "Unknown integer operation")),
    };
    Action::return_values([result(vm, n, fixed)?])
}

#[cfg(test)]
include!("reverse_field_tests.rs");
#[cfg(test)]
#[path = "bit_count_tests.rs"]
mod bit_count_tests;
#[cfg(test)]
#[path = "bit_query_tests.rs"]
mod bit_query_tests;
