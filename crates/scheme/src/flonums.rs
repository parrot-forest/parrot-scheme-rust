use crate::{Error, ErrorKind, Number, Result, heap::Value, primitives::Action, vm::Vm};
use alloc::{vec, vec::Vec};
use num_traits::ToPrimitive;

pub(crate) const NAMES: &[&str] = &[
    "flonum?",
    "real->flonum",
    "fixnum->flonum",
    "fl=?",
    "fl<?",
    "fl>?",
    "fl<=?",
    "fl>=?",
    "flinteger?",
    "flzero?",
    "flpositive?",
    "flnegative?",
    "flodd?",
    "fleven?",
    "flfinite?",
    "flinfinite?",
    "flnan?",
    "fl+",
    "fl-",
    "fl*",
    "fl/",
    "flmin",
    "flmax",
    "flabs",
    "flnumerator",
    "fldenominator",
    "flfloor",
    "flceiling",
    "fltruncate",
    "flround",
    "fldiv",
    "flmod",
    "fldiv0",
    "flmod0",
    "fldiv-and-mod",
    "fldiv0-and-mod0",
    "flexp",
    "fllog",
    "flsin",
    "flcos",
    "fltan",
    "flasin",
    "flacos",
    "flatan",
    "flsqrt",
    "flexpt",
];
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}

fn operand(vm: &Vm, value: &Value) -> Result<f64> {
    match vm.number_optional(value) {
        Some(Number::Inexact(n)) => Ok(*n),
        _ => Err(assertion("Expected flonum")),
    }
}

fn variadic(vm: &mut Vm, op: &str, args: &[Value]) -> Result<Action> {
    let mut previous = None;
    let mut result = if op == "*" { 1.0 } else { 0.0 };
    let mut matches = true;
    for block in args.chunks(16) {
        vm.charge_work((block.len() / 16) as u64)?;
        for value in block {
            let n = operand(vm, value)?;
            if let Some(last) = previous {
                match op {
                    "=?" => matches &= last == n,
                    "<?" => matches &= last < n,
                    ">?" => matches &= last > n,
                    "<=?" => matches &= last <= n,
                    ">=?" => matches &= last >= n,
                    "+" => result += n,
                    "-" => result -= n,
                    "*" => result *= n,
                    "/" => result /= n,
                    "min" | "max" => {
                        if result.is_nan() || n.is_nan() {
                            result = f64::NAN;
                        } else if (op == "min" && n.total_cmp(&result).is_lt())
                            || (op == "max" && n.total_cmp(&result).is_gt())
                        {
                            result = n;
                        }
                    }
                    _ => unreachable!("validated variadic flonum operation"),
                }
            } else {
                result = n;
            }
            previous = Some(n);
        }
    }
    if op.ends_with('?') {
        return Action::return_values([Value::Boolean(matches)]);
    }
    if args.len() == 1 {
        result = match op {
            "-" => -result,
            "/" => 1.0 / result,
            "min" | "max" if result.is_nan() => f64::NAN,
            _ => result,
        };
    }
    Action::return_values([vm.num(Number::Inexact(result))?])
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, mut args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &mut args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &mut Vec<Value>) -> Result<Action> {
    let (min, max) = match name {
        "fl+" | "fl*" => (0, usize::MAX),
        "fl-" | "fl/" | "flmin" | "flmax" => (1, usize::MAX),
        "fl=?" | "fl<?" | "fl>?" | "fl<=?" | "fl>=?" => (2, usize::MAX),
        "flatan" | "fllog" => (1, 2),
        "flexpt" | "fldiv" | "flmod" | "fldiv0" | "flmod0" | "fldiv-and-mod"
        | "fldiv0-and-mod0" => (2, 2),
        _ => (1, 1),
    };
    if !(min..=max).contains(&args.len()) {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Flonum argument count mismatch",
        ));
    }
    if name == "flonum?" {
        return Action::return_values([Value::Boolean(matches!(
            vm.number_optional(&args[0]),
            Some(Number::Inexact(_))
        ))]);
    }
    if name == "real->flonum" || name == "fixnum->flonum" {
        let n = vm
            .number_ref(&args[0])
            .map_err(|_| assertion("Expected real number"))?;
        n.real()?;
        if name == "fixnum->flonum"
            && !matches!(n, Number::Exact(r) if r.is_integer() && r.numer().to_i128().is_some_and(|n| (-(1i128 << 60)..(1i128 << 60)).contains(&n)))
        {
            return Err(assertion("Expected fixnum"));
        }
        let value = crate::runtime_costs::integers(vm, &[n], || Ok(n.as_f64()))?;
        return Action::return_values([vm.num(Number::Inexact(value))?]);
    }
    let op = &name[2..];
    if max == usize::MAX {
        return variadic(vm, op, args);
    }
    let mut operands = [0.0; 2];
    let ns = &mut operands[..args.len()];
    for (slot, value) in ns.iter_mut().zip(args.iter()) {
        *slot = operand(vm, value)?;
    }
    let boolean = match op {
        "integer?" => Some(ns[0].is_finite() && ns[0] % 1.0 == 0.0),
        "zero?" => Some(ns[0] == 0.0),
        "positive?" => Some(ns[0] > 0.0),
        "negative?" => Some(ns[0] < 0.0),
        "finite?" => Some(ns[0].is_finite()),
        "infinite?" => Some(ns[0].is_infinite()),
        "nan?" => Some(ns[0].is_nan()),
        "odd?" | "even?" => {
            if !ns[0].is_finite() || ns[0] % 1.0 != 0.0 {
                return Err(assertion("Expected integer-valued flonum"));
            }
            Some((ns[0] % 2.0 == 0.0) == (op == "even?"))
        }
        _ => None,
    };
    if let Some(b) = boolean {
        return Action::return_values([Value::Boolean(b)]);
    }
    let value = match op {
        "abs" => ns[0].abs(),
        "numerator" if ns[0] == 0.0 || !ns[0].is_finite() => ns[0],
        "denominator" if ns[0] == 0.0 || ns[0].is_infinite() => 1.0,
        "denominator" if ns[0].is_nan() => f64::NAN,
        "sqrt" => libm::sqrt(ns[0]),
        "exp" => libm::exp(ns[0]),
        "log" => {
            if ns.len() == 2 {
                libm::log(ns[0]) / libm::log(ns[1])
            } else {
                libm::log(ns[0])
            }
        }
        "sin" => crate::strict_math::sin(ns[0]),
        "cos" => crate::strict_math::cos(ns[0]),
        "tan" => libm::tan(ns[0]),
        "asin" => libm::asin(ns[0]),
        "acos" => libm::acos(ns[0]),
        "atan" => {
            if ns.len() == 2 {
                libm::atan2(ns[0], ns[1])
            } else {
                libm::atan(ns[0])
            }
        }
        "expt" => libm::pow(ns[0], ns[1]),
        "div" | "mod" | "div0" | "mod0" | "div-and-mod" | "div0-and-mod0"
            if ns[1] == 0.0 || !ns[0].is_finite() =>
        {
            let n = vm.num(Number::Inexact(f64::NAN))?;
            return Ok(Action::Return(if op.contains("and") {
                vec![n.clone(), n]
            } else {
                vec![n]
            }));
        }
        "numerator" | "denominator" => return crate::primitives::call_retained(vm, op, args),
        _ => return crate::numeric::call_retained(vm, op, args),
    };
    Action::return_values([vm.num(Number::Inexact(value))?])
}
