pub(crate) mod operands;
pub(crate) mod rounding;
use crate::{Error, ErrorKind, Number, Result, heap::Value, primitives::Action, vm::Vm};
use alloc::{boxed::Box, vec::Vec};
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

pub(crate) const NAMES: &[&str] = &[
    "floor",
    "ceiling",
    "truncate",
    "round",
    "rationalize",
    "div",
    "mod",
    "div0",
    "mod0",
    "div-and-mod",
    "div0-and-mod0",
    "gcd",
    "lcm",
    "expt",
    "sqrt",
    "exp",
    "log",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "finite?",
    "infinite?",
    "nan?",
];
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
pub(crate) fn exact(n: &Number) -> Result<BigRational> {
    match n {
        Number::Exact(n) => Ok(n.clone()),
        Number::Inexact(n) => {
            BigRational::from_float(*n).ok_or_else(|| assertion("Expected finite real number"))
        }
        Number::Complex(_) => Err(assertion("Expected real number")),
    }
}
pub(crate) fn inexact(n: BigRational, yes: bool) -> Number {
    let n = Number::Exact(n);
    if yes { Number::Inexact(n.as_f64()) } else { n }
}
fn division_results(
    vm: &Vm,
    x: &BigRational,
    y: &BigRational,
    balanced: bool,
) -> Result<(BigRational, BigRational)> {
    // On the common-denominator grid the Euclidean remainder is nonnegative,
    // independently of the sign of the divisor.
    let (scale, dividend, divisor) = crate::runtime_costs::rationals(vm, &[x, y], || {
        let gcd = x.denom().gcd(y.denom());
        let scale = y.denom() / &gcd;
        let dividend = x.numer() * &scale;
        let divisor = y.numer().abs() * (x.denom() / gcd);
        Ok((scale, dividend, divisor))
    })?;
    crate::runtime_costs::bigints(vm, &[&dividend, &divisor], || {
        let (mut q, mut r) = dividend.div_mod_floor(&divisor);
        if balanced && (&r << 1usize) >= divisor {
            q += 1;
            r -= &divisor;
        }
        if y.is_negative() {
            q = -q;
        }
        let remainder = if r.is_zero() {
            BigRational::zero()
        } else {
            BigRational::new(r, x.denom() * scale)
        };
        Ok((BigRational::from_integer(q), remainder))
    })
}

pub(crate) fn collect_operands<T: operands::Operand>(
    vm: &mut Vm,
    args: &[Value],
    mut convert: impl FnMut(&Vm, &Value) -> Result<T>,
) -> Result<Vec<T>> {
    let mut operands = Vec::new();
    let outcome = (|| {
        for arg in args {
            let value = convert(vm, arg)?;
            operands.try_reserve(1).map_err(|_| {
                Error::allocation_failed("Numeric operand buffer allocation failed")
            })?;
            operands.push(value);
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        T::retain(vm, operands);
        return Err(error);
    }
    Ok(operands)
}

pub(crate) fn run_work(vm: &mut Vm, mut work: crate::native_work::NativeWork) -> Result<Action> {
    if vm.is_running() {
        // Allocate a fixed, empty state first. The real operands stay outside
        // FallibleBox until allocation succeeds, without unsafe or a newer MSRV.
        let admission = (|| {
            crate::runtime_costs::reserve(
                vm,
                0,
                core::mem::size_of::<crate::native_work::NativeWork>() as u64,
            )?;
            let empty = crate::native_work::NativeWork::ArithmeticFold(
                crate::native_work::ArithmeticFold::new(Number::Inexact(0.0), Vec::new(), '+'),
            );
            <Box<_> as fallible_collections::FallibleBox<_>>::try_new(empty)
                .map_err(|_| Error::allocation_failed("Numeric work state allocation failed"))
        })();
        let mut pending = match admission {
            Ok(pending) => pending,
            Err(error) => {
                if let Some(operands) = work.take_unpublished_operands() {
                    vm.retire_numeric_operands(operands);
                }
                return Err(error);
            }
        };
        *pending = work;
        Ok(Action::Work(crate::native_work::PendingWork::Numeric(
            pending,
        )))
    } else {
        let value = work.finish(vm)?;
        Action::return_values([vm.num(value)?])
    }
}
pub(crate) fn scale(n: &BigRational, shift: i64) -> BigRational {
    if shift >= 0 {
        BigRational::new(n.numer() << shift as usize, n.denom().clone())
    } else {
        BigRational::new(n.numer().clone(), n.denom() << (-shift) as usize)
    }
}
pub(crate) fn log_positive(n: &Number) -> f64 {
    if let Number::Exact(n) = n {
        if n.is_positive() {
            if (n.numer() << 1usize) >= *n.denom() && *n.numer() <= (n.denom() << 1usize) {
                return libm::log1p(Number::Exact(n - BigRational::one()).as_f64());
            }
            let shift = n.numer().bits() as i64 - n.denom().bits() as i64;
            return libm::log(Number::Exact(scale(n, -shift)).as_f64())
                + (shift as f64) * core::f64::consts::LN_2;
        }
    }
    libm::log(n.as_f64())
}
fn log_for_division(vm: &Vm, input: &Number) -> Result<Number> {
    let log = log_positive(input);
    if let Number::Exact(ratio) = input {
        if log.abs() < f64::MIN_POSITIVE && !ratio.is_one() {
            // At this scale log1p(x)/x rounds to one. Preserve the exact x until division.
            return crate::runtime_costs::rationals(vm, &[ratio], || {
                Ok(Number::Exact(ratio - BigRational::one()))
            });
        }
    }
    Ok(Number::Inexact(log))
}
fn scaled_sqrt(n: &BigRational) -> f64 {
    let shift = (n.numer().bits() as i64 - n.denom().bits() as i64) & !1;
    libm::scalbn(
        libm::sqrt(Number::Exact(scale(n, -shift)).as_f64()),
        (shift / 2) as i32,
    )
}

fn real_inverse_circular(vm: &Vm, input: &Number, cosine: bool) -> Result<Number> {
    use core::f64::consts::{FRAC_PI_2, PI};

    let x = input.as_f64();
    let magnitude = x.abs();
    let real_value = || Number::Inexact(if cosine { libm::acos(x) } else { libm::asin(x) });
    let height = if let (Number::Exact(ratio), true) = (input, (0.5..=2.0).contains(&magnitude)) {
        // Preserve the distance to the branch point even when binary64 rounds x to +/-1.
        let offset = crate::runtime_costs::rationals(vm, &[ratio], || {
            Ok(ratio.numer().abs() - ratio.denom())
        })?;
        if offset.is_zero() {
            return Ok(real_value());
        }
        let inside = offset.is_negative();
        let delta = BigRational::new(offset.abs(), ratio.denom().clone());
        let root = scaled_sqrt(&scale(&delta, 1));
        let distance = Number::Exact(delta).as_f64();
        if inside {
            let theta = libm::atan2(root * libm::sqrt(1.0 - distance / 2.0), magnitude);
            return Ok(Number::Inexact(if !cosine {
                libm::copysign(FRAC_PI_2 - theta, x)
            } else if x > 0.0 {
                theta
            } else {
                PI - theta
            }));
        }
        libm::log1p(distance + root * libm::sqrt(1.0 + distance / 2.0))
    } else if magnitude > 1.0 {
        if magnitude < 2.0 {
            let delta = magnitude - 1.0;
            libm::log1p(delta + libm::sqrt(delta * (magnitude + 1.0)))
        } else {
            let log = match input {
                Number::Exact(r) => log_positive(&Number::Exact(r.abs())),
                _ => libm::log(magnitude),
            };
            let inv = 1.0 / magnitude;
            log + libm::log1p(libm::sqrt((1.0 - inv) * (1.0 + inv)))
        }
    } else {
        return Ok(real_value());
    };
    let real = if !cosine {
        libm::copysign(FRAC_PI_2, x)
    } else if x > 0.0 {
        0.0
    } else {
        PI
    };
    Number::rectangular(
        Number::Inexact(real),
        Number::Inexact(libm::copysign(height, if cosine { x } else { -x })),
    )
}
pub(crate) fn atan2(y: &Number, x: &Number) -> f64 {
    match y {
        Number::Inexact(ordinate) if *ordinate == 0.0 && x.is_exact() && x.is_zero() => {
            return libm::copysign(core::f64::consts::FRAC_PI_2, *ordinate);
        }
        _ => {}
    }
    if [y, x]
        .iter()
        .any(|n| matches!(n,Number::Inexact(v) if !v.is_finite()))
    {
        let finite = |n: &Number| {
            if let Number::Exact(r) = n {
                Number::Exact(BigRational::from_integer(r.numer().signum())).as_f64()
            } else {
                n.as_f64()
            }
        };
        return libm::atan2(finite(y), finite(x));
    }
    let ns = [y, x];
    let n = ns.map(|value| exact(value).expect("finite real operands"));
    let shift = n
        .iter()
        .filter(|n| !n.is_zero())
        .map(|n| n.numer().bits() as i64 - n.denom().bits() as i64)
        .max()
        .unwrap_or(0);
    let [y, x] = [0, 1].map(|index| {
        if n[index].is_zero() {
            ns[index].as_f64()
        } else {
            Number::Exact(scale(&n[index], -shift)).as_f64()
        }
    });
    // StrictMath reconstructs the left quadrant from a split pi. When the
    // ordinate dominates, this rounds one ULP above pi/2 in magnitude.
    let high_word = |v: f64| (v.abs().to_bits() >> 32) as i32;
    if x < 0.0 && (high_word(y) - high_word(x)) >> 20 > 60 {
        let half_pi = core::f64::consts::FRAC_PI_2;
        return libm::copysign(f64::from_bits(half_pi.to_bits() + 1), y);
    }
    libm::atan2(y, x)
}
fn trig_name(name: &str) -> &'static str {
    match name {
        "exp" => "exp",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        _ => unreachable!("checked trigonometric primitive"),
    }
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
    let (min, max) = match name {
        "gcd" | "lcm" => (0, usize::MAX),
        "atan" | "log" => (1, 2),
        "rationalize" | "expt" | "div" | "mod" | "div0" | "mod0" | "div-and-mod"
        | "div0-and-mod0" => (2, 2),
        _ => (1, 1),
    };
    if !(min..=max).contains(&args.len()) {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Numeric argument count mismatch",
        ));
    }
    let mut ns = collect_operands(vm, args, |vm, v| {
        vm.number(v).map_err(|error| {
            if name == "expt" && error.kind == ErrorKind::Type {
                assertion("Expected number")
            } else {
                error
            }
        })
    })?;
    let result = call_operands(vm, name, &mut ns);
    operands::Operand::retain(vm, ns);
    result
}

fn call_operands(vm: &mut Vm, name: &str, ns: &mut Vec<Number>) -> Result<Action> {
    if !matches!(
        name,
        "expt" | "sqrt" | "exp" | "log" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan"
    ) || name == "atan" && ns.len() == 2
    {
        for n in ns.iter() {
            n.real()?;
        }
    }
    vm.charge_work(0)?;
    if name == "log" && ns.iter().any(|n| n.is_exact() && n.is_zero()) {
        return Err(assertion("Logarithm of exact zero"));
    }
    if name == "expt" && ns[0].is_zero() {
        let result = if ns[1].is_zero() {
            if ns.iter().all(Number::is_exact) {
                Number::one()
            } else {
                Number::Inexact(1.0)
            }
        } else if ns[1].parts().0.compare(&Number::integer(0)) == Some(core::cmp::Ordering::Greater)
        {
            if ns.iter().all(Number::is_exact) {
                Number::integer(0)
            } else {
                Number::Inexact(0.0)
            }
        } else {
            return Err(Error::try_message(
                ErrorKind::Unsupported,
                "Undefined zero exponentiation",
            ));
        };
        return Action::return_values([vm.num(result)?]);
    }
    let complex = ns.iter().any(|n| matches!(n, Number::Complex(_)))
        || name == "log"
            && ns
                .iter()
                .any(|n| n.compare(&Number::integer(0)) == Some(core::cmp::Ordering::Less))
        || matches!(name, "sqrt" | "log" | "expt")
            && ns[0].compare(&Number::integer(0)) == Some(core::cmp::Ordering::Less);
    let exact_power = name == "expt" && ns[0].is_exact() && ns[1].as_integer().is_ok();
    if name == "expt" && !exact_power {
        return Action::return_values([vm.num(crate::complex::power(vm, &ns[0], &ns[1])?)?]);
    }
    if complex && !exact_power {
        if matches!(ns[0], Number::Complex(_))
            && ns[0].is_exact()
            && matches!(name, "exp" | "sin" | "cos" | "tan")
        {
            let (real, imaginary) = core::mem::take(ns).into_iter().next().unwrap().into_parts();
            let (angle, other) = if name == "exp" {
                (imaginary, real)
            } else {
                (real, imaginary)
            };
            return crate::angle_work::Projection::Complex(trig_name(name), other).start(vm, angle);
        }
        return Action::return_values([vm.num(crate::complex::transcendental(vm, name, ns)?)?]);
    }
    if matches!(name, "finite?" | "infinite?" | "nan?") {
        let b = match name {
            "finite?" => matches!(ns[0], Number::Exact(_)) || ns[0].as_f64().is_finite(),
            "infinite?" => matches!(ns[0],Number::Inexact(n) if n.is_infinite()),
            _ => matches!(ns[0],Number::Inexact(n) if n.is_nan()),
        };
        return Action::return_values([Value::Boolean(b)]);
    }
    let value = match name {
        "floor" | "ceiling" | "truncate" | "round" => {
            let operand = core::mem::take(ns)
                .into_iter()
                .next()
                .expect("unary rounding arity checked");
            return rounding::start(vm, name, operand);
        }
        "rationalize" => {
            let work = crate::native_work::NativeWork::Rationalize(
                crate::native_work::Rationalize::new(vm, &ns[0], &ns[1])?,
            );
            return run_work(vm, work);
        }
        "gcd" | "lcm" => {
            let work = crate::native_work::NativeWork::IntegerFold(
                crate::native_work::IntegerFold::new(core::mem::take(ns), name == "lcm"),
            );
            return run_work(vm, work);
        }
        "div" | "mod" | "div0" | "mod0" | "div-and-mod" | "div0-and-mod0" => {
            let zero_divisor = ns[1].is_zero();
            if zero_divisor && ns.iter().all(Number::is_exact) {
                return Err(assertion("Integer division requires a nonzero divisor"));
            }
            let (q, r) = if zero_divisor
                || ns
                    .iter()
                    .any(|n| matches!(n, Number::Inexact(x) if !x.is_finite()))
            {
                (Number::Inexact(f64::NAN), Number::Inexact(f64::NAN))
            } else {
                let (x, y) = crate::runtime_costs::integers(vm, &[&ns[0], &ns[1]], || {
                    Ok((exact(&ns[0])?, exact(&ns[1])?))
                })?;
                let (q, r) = division_results(vm, &x, &y, name.contains('0'))?;
                let approx = ns.iter().any(|n| matches!(n, Number::Inexact(_)));
                (inexact(q, approx), inexact(r, approx))
            };
            if name.contains("and") {
                return Action::return_values([vm.num(q)?, vm.num(r)?]);
            }
            if name.starts_with("div") { q } else { r }
        }
        "expt" => {
            if let (true, Ok(power)) = (ns[0].is_exact(), ns[1].as_integer()) {
                let magnitude = power.magnitude();
                let limit =
                    crate::power_work::ExactPower::exponent_limit(&ns[0], vm.limits.exact_bits());
                let exponent = match magnitude.to_u32() {
                    Some(n) if u64::from(n) <= limit => n,
                    _ => {
                        let (real, imaginary) = ns[0].parts();
                        let axis = if real.is_zero() {
                            imaginary
                        } else if imaginary.is_zero() {
                            real
                        } else {
                            return Err(Error::try_message(
                                ErrorKind::Restriction,
                                "Exact power exceeds the supported result size",
                            ));
                        };
                        if !matches!(axis, Number::Exact(q) if q.is_integer() && q.numer().magnitude().is_one())
                        {
                            return Err(Error::try_message(
                                ErrorKind::Restriction,
                                "Exact power exceeds the supported result size",
                            ));
                        }
                        u32::from(magnitude.bit(0)) | (u32::from(magnitude.bit(1)) << 1)
                    }
                };
                let work = crate::power_work::ExactPower::new(
                    ns[0].try_copy()?,
                    exponent,
                    power.is_negative(),
                    vm.limits.exact_bits(),
                );
                return run_work(vm, crate::native_work::NativeWork::Power(work));
            } else {
                Number::Inexact(libm::pow(ns[0].as_f64(), ns[1].as_f64()))
            }
        }
        "sqrt" => {
            if let Number::Exact(n) = &ns[0] {
                if n.is_negative() {
                    return Err(Error::try_message(
                        ErrorKind::Unsupported,
                        "Complex square root pending",
                    ));
                }
                let a = n.numer().sqrt();
                let b = n.denom().sqrt();
                if &a * &a == *n.numer() && &b * &b == *n.denom() {
                    Number::Exact(BigRational::new(a, b))
                } else {
                    Number::Inexact(scaled_sqrt(n))
                }
            } else {
                Number::Inexact(libm::sqrt(ns[0].as_f64()))
            }
        }
        "log" => Number::Inexact(if ns.len() == 2 {
            let top = log_for_division(vm, &ns[0])?;
            let bottom = log_for_division(vm, &ns[1])?;
            match (&top, &bottom) {
                (Number::Inexact(a), Number::Inexact(b)) => a / b,
                _ => crate::runtime_costs::integers(vm, &[&top, &bottom], || {
                    // Only the rounded real is exposed to Scheme.
                    Ok(top.calculate(&bottom, '/', u64::MAX)?.as_f64())
                })?,
            }
        } else {
            log_positive(&ns[0])
        }),
        "atan" => Number::Inexact(if ns.len() == 2 {
            atan2(&ns[0], &ns[1])
        } else {
            libm::atan(ns[0].as_f64())
        }),
        "asin" | "acos" => real_inverse_circular(vm, &ns[0], name == "acos")?,
        "sin" | "cos" | "tan" if ns[0].is_exact() => {
            let angle = core::mem::take(ns)
                .into_iter()
                .next()
                .expect("checked unary arity");
            return crate::angle_work::Projection::Real(trig_name(name)).start(vm, angle);
        }
        _ => {
            let n = ns[0].as_f64();
            Number::Inexact(match name {
                "exp" => libm::exp(n),
                "sin" => crate::strict_math::sin(n),
                "cos" => crate::strict_math::cos(n),
                "tan" => libm::tan(n),
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::Unsupported,
                        "Unknown numeric operation",
                    ));
                }
            })
        }
    };
    Action::return_values([vm.num(value)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ResourceLimits, resources::ResourceBudget};

    #[test]
    fn atan2_scaling_preserves_signed_axes_and_oversized_ratios() {
        use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let huge = Number::Exact(BigRational::new(
            num_bigint::BigInt::from(1) << 4096usize,
            3.into(),
        ));
        for sign in [1.0, -1.0] {
            let zero = Number::Inexact(sign * 0.0);
            for (x, expected) in [
                (Number::integer(1), sign * 0.0),
                (Number::integer(-1), sign * PI),
                (Number::integer(0), sign * FRAC_PI_2),
            ] {
                assert_eq!(atan2(&zero, &x).to_bits(), expected.to_bits());
            }
            assert_eq!(
                atan2(&Number::Inexact(sign * f64::INFINITY), &huge).to_bits(),
                (sign * FRAC_PI_2).to_bits()
            );
        }
        assert_eq!(atan2(&huge, &huge).to_bits(), FRAC_PI_4.to_bits());
        assert_eq!(
            atan2(&Number::integer(1), &Number::Inexact(-1e-30)).to_bits(),
            FRAC_PI_2.to_bits() + 1
        );
    }

    fn power_machine(base: Number, power: i64, allocation: u64, work: u64) -> (Vm, Vec<Value>) {
        budgeted_machine(base, Number::integer(power), allocation, work)
    }

    fn budgeted_machine(
        left: Number,
        right: Number,
        allocation: u64,
        work: u64,
    ) -> (Vm, Vec<Value>) {
        let mut vm = Vm::default();
        let args = alloc::vec![vm.num(left).unwrap(), vm.num(right).unwrap()];
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: allocation,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        ));
        (vm, args)
    }

    #[test]
    fn exact_power_internal_multiplications_cannot_bypass_work_budget() {
        let (mut vm, args) = power_machine(Number::integer(-1), 65536, 1 << 20, 32);
        let error = call(&mut vm, "expt", args)
            .err()
            .expect("internal powers must consume work");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"));
        assert!(vm.resources().work_units <= 32);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn exact_power_internal_multiplications_cannot_bypass_allocation_budget() {
        let (mut vm, args) = power_machine(Number::integer(-1), 65536, 128, 1_000_000);
        let error = call(&mut vm, "expt", args)
            .err()
            .expect("internal powers must reserve workspace");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        assert!(vm.resources().allocation_bytes <= 128);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn exact_power_rechecks_growing_intermediates() {
        let (mut vm, args) = power_machine(Number::integer(3), 4096, 8192, 1_000_000_000);
        let error = call(&mut vm, "expt", args)
            .err()
            .expect("growing factors must reserve workspace");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        assert!(vm.resources().allocation_bytes <= 8192);
    }

    #[test]
    fn exact_power_checks_cancellation_before_internal_arithmetic() {
        let (mut vm, args) = power_machine(Number::integer(-1), 65536, 128, 1);
        vm.cancellation.cancel();
        assert_eq!(
            call(&mut vm, "expt", args).err().unwrap().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn exact_power_budgeted_path_preserves_rational_and_complex_results() {
        for (source, expected) in [
            ("(expt -1 65536)", "1"),
            ("(expt 3 -4)", "1/81"),
            ("(expt 3/2 4)", "81/16"),
            ("(expt 1+1i 4)", "-4"),
            ("(expt 0 0)", "1"),
        ] {
            let mut vm = Vm::default();
            assert_eq!(vm.eval(source).unwrap().values, [expected], "{source}");
        }
    }

    fn rationalize_machine(allocation: u64, work: u64) -> (Vm, Vec<Value>) {
        budgeted_machine(
            Number::Exact(BigRational::new(121393.into(), 196418.into())),
            Number::Exact(BigRational::new(1.into(), 1_000_000_000_000i64.into())),
            allocation,
            work,
        )
    }

    #[test]
    fn zero_tolerance_returns_the_exact_input_with_a_small_work_budget() {
        let x = Number::Exact(BigRational::new(121393.into(), 196418.into()));
        let (mut vm, args) = budgeted_machine(x.clone(), Number::integer(0), 1 << 20, 32);
        let Action::Return(values) = call(&mut vm, "rationalize", args).unwrap() else {
            panic!("expected the exact input");
        };
        assert_eq!(values.len(), 1);
        assert!(vm.number(&values[0]).unwrap().equivalent(&x));
        assert!(vm.resources().work_units <= 32);
    }

    #[test]
    fn rationalize_iterations_cannot_bypass_work_budget() {
        let (mut vm, args) = rationalize_machine(1 << 20, 32);
        let error = call(&mut vm, "rationalize", args)
            .err()
            .expect("continued fractions must consume work");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"));
        assert!(vm.resources().work_units <= 32);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn rationalize_iterations_cannot_bypass_allocation_budget() {
        let (mut vm, args) = rationalize_machine(128, 1_000_000);
        let error = call(&mut vm, "rationalize", args)
            .err()
            .expect("continued fractions must reserve workspace");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        assert!(vm.resources().allocation_bytes <= 128);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn rationalize_checks_cancellation_before_internal_arithmetic() {
        let (mut vm, args) = rationalize_machine(128, 1);
        vm.cancellation.cancel();
        assert_eq!(
            call(&mut vm, "rationalize", args).err().unwrap().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(vm.resources(), Default::default());
    }

    #[test]
    fn rationalize_budgeted_path_preserves_interval_and_sign_semantics() {
        for (source, expected) in [
            ("(rationalize 121393/196418 0)", "121393/196418"),
            ("(rationalize -121393/196418 0)", "-121393/196418"),
            ("(rationalize 3/10 -1/10)", "1/3"),
            ("(rationalize 1/10 1)", "0"),
            ("(rationalize 1/10 +inf.0)", "0.0"),
        ] {
            assert_eq!(
                Vm::default().eval(source).unwrap().values,
                [expected],
                "{source}"
            );
        }
    }
}
