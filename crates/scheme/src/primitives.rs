use crate::{
    Error, ErrorKind, Number, Result,
    container_fill::ContainerFill,
    heap::{Object, Value},
    vm::{Bundle, Vm},
};
use alloc::{string::String, vec::Vec};
use core::cmp::Ordering;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

pub(crate) mod bytevector_copy;
#[cfg(test)]
mod bytevector_copy_tests;
pub(crate) mod character_comparison;
#[cfg(test)]
mod character_comparison_tests;
pub(crate) mod extrema;
#[cfg(test)]
mod extrema_tests;
pub(crate) mod failure_condition;
pub(crate) mod list_append;
#[cfg(test)]
mod list_append_tests;
pub(crate) mod list_apply;
#[cfg(test)]
mod list_apply_tests;
pub(crate) mod list_conversion;
#[cfg(test)]
mod list_conversion_tests;
pub(crate) mod list_copy;
#[cfg(test)]
mod list_copy_tests;
pub(crate) mod list_index;
#[cfg(test)]
mod list_index_tests;
pub(crate) mod list_search;
#[cfg(test)]
mod list_search_tests;
pub(crate) mod list_shape;
#[cfg(test)]
mod list_shape_tests;
pub(crate) mod numeric_comparison;
#[cfg(test)]
mod numeric_comparison_tests;
pub(crate) mod scalar_equality;
#[cfg(test)]
mod scalar_equality_tests;
pub(crate) mod sequence_list;
#[cfg(test)]
mod sequence_list_tests;
pub(crate) mod string_append;
#[cfg(test)]
mod string_append_tests;
pub(crate) mod string_comparison;
#[cfg(test)]
mod string_comparison_tests;
pub(crate) mod string_constructor;
#[cfg(test)]
mod string_constructor_tests;
pub(crate) mod string_copy;
#[cfg(test)]
mod string_copy_tests;
pub(crate) mod structural_equality;
#[cfg(test)]
mod structural_equality_tests;
pub(crate) mod symbol_text;

pub(crate) const NAMES: &[&str] = &[
    "+",
    "-",
    "*",
    "/",
    "=",
    "<",
    ">",
    "<=",
    ">=",
    "zero?",
    "positive?",
    "negative?",
    "odd?",
    "even?",
    "abs",
    "max",
    "min",
    "number?",
    "complex?",
    "real?",
    "rational?",
    "integer?",
    "exact?",
    "inexact?",
    "exact",
    "inexact",
    "exact->inexact",
    "inexact->exact",
    "numerator",
    "denominator",
    "quotient",
    "remainder",
    "modulo",
    "number->string",
    "string->number",
    "not",
    "boolean?",
    "boolean=?",
    "eq?",
    "eqv?",
    "equal?",
    "symbol?",
    "symbol=?",
    "symbol->string",
    "string->symbol",
    "procedure?",
    "cons",
    "car",
    "cdr",
    "caar",
    "cadr",
    "cdar",
    "cddr",
    "caaar",
    "caadr",
    "cadar",
    "caddr",
    "cdaar",
    "cdadr",
    "cddar",
    "cdddr",
    "caaaar",
    "caaadr",
    "caadar",
    "caaddr",
    "cadaar",
    "cadadr",
    "caddar",
    "cadddr",
    "cdaaar",
    "cdaadr",
    "cdadar",
    "cdaddr",
    "cddaar",
    "cddadr",
    "cdddar",
    "cddddr",
    "set-car!",
    "set-cdr!",
    "pair?",
    "null?",
    "list?",
    "list",
    "length",
    "append",
    "reverse",
    "list-ref",
    "list-tail",
    "memq",
    "memv",
    "member",
    "assq",
    "assv",
    "assoc",
    "vector?",
    "vector",
    "make-vector",
    "vector-length",
    "vector-ref",
    "vector-set!",
    "vector-fill!",
    "vector->list",
    "list->vector",
    "string?",
    "string",
    "make-string",
    "string-length",
    "string-ref",
    "string-set!",
    "string-fill!",
    "substring",
    "string-append",
    "string-copy",
    "string->list",
    "list->string",
    "string=?",
    "string<?",
    "string>?",
    "string<=?",
    "string>=?",
    "char?",
    "char->integer",
    "integer->char",
    "char=?",
    "char<?",
    "char>?",
    "char<=?",
    "char>=?",
    "bytevector?",
    "make-bytevector",
    "bytevector-length",
    "bytevector-u8-ref",
    "bytevector-u8-set!",
    "bytevector-copy",
    "bytevector-fill!",
    "u8-list->bytevector",
    "bytevector->u8-list",
    "apply",
    "values",
    "call-with-values",
    "call/cc",
    "call-with-current-continuation",
    "display",
    "write",
    "newline",
    "write-char",
    "exit",
    "assertion-violation",
    "error",
    "dynamic-wind",
    "with-exception-handler",
    "raise",
    "raise-continuable",
];
pub(crate) enum Action {
    Work(crate::native_work::PendingWork),
    #[cfg(feature = "std")]
    Suspend,
    Return(Bundle),
    Apply(Value, Bundle),
    Initialize(Value, Bundle),
    Values(Value, Value),
    Capture(Value),
    Wind(Value, Value, Value),
    WithHandler(Value, Value),
    Raise(Value, bool),
    RaiseCoded(Value, ErrorKind),
    Exit(i32),
}
impl Action {
    pub(crate) fn return_values<const N: usize>(values: [Value; N]) -> Result<Self> {
        Ok(Self::Return(crate::vm::return_bundle(values)?))
    }
}
fn err(kind: ErrorKind, msg: &str) -> Error {
    Error::try_message(kind, msg)
}
fn arity(a: &[Value], min: usize, max: usize) -> Result<()> {
    if a.len() < min || a.len() > max {
        Err(err(ErrorKind::Arity, "Primitive argument count mismatch"))
    } else {
        Ok(())
    }
}
fn exact_int(vm: &Vm, v: &Value) -> Result<BigInt> {
    vm.number(v)?.as_integer()
}
fn index(vm: &Vm, v: &Value, max: usize) -> Result<usize> {
    vm.number_ref(v)?.as_index(max.min(i32::MAX as usize))
}
pub(crate) fn collection_index(vm: &Vm, value: &Value) -> Result<usize> {
    index(vm, value, i32::MAX as usize)
}
pub(crate) fn bounded_length(vm: &Vm, v: &Value) -> Result<usize> {
    let n = vm.number_ref(v)?.integer_ref()?;
    if n.is_negative() {
        return Err(err(ErrorKind::Assertion, "Expected nonnegative length"));
    }
    n.to_usize().filter(|n| *n < 1_048_576).ok_or_else(|| {
        err(
            ErrorKind::Unsupported,
            "Length exceeds implementation limit 1048575",
        )
    })
}
fn string<'a>(vm: &'a Vm, v: &Value) -> Result<&'a [char]> {
    match vm.heap.get(v)? {
        Object::String(s, _) => Ok(s),
        _ => Err(err(ErrorKind::Type, "Expected string")),
    }
}
fn sequence_buffer<T>(vm: &Vm, length: usize) -> Result<Vec<T>> {
    vm.charge_work(length as u64)?;
    vm.check_allocation(length, core::mem::size_of::<T>())?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(length)
        .map_err(|_| Error::allocation_failed("Sequence buffer allocation failed"))?;
    Ok(result)
}
fn character(v: &Value) -> Result<char> {
    if let Value::Character(c) = v {
        Ok(*c)
    } else {
        Err(err(ErrorKind::Type, "Expected character"))
    }
}
fn pair(vm: &Vm, v: &Value) -> Result<(Value, Value, bool)> {
    vm.heap.get(v)?;
    vm.heap
        .pair_fields(v)
        .map(|(car, cdr, mutable)| (car.clone(), cdr, mutable))
        .ok_or_else(|| err(ErrorKind::Type, "Expected pair"))
}
fn vector<'a>(vm: &'a Vm, v: &Value) -> Result<&'a [Value]> {
    match vm.heap.get(v)? {
        Object::Vector(xs, _) => Ok(xs),
        _ => Err(err(ErrorKind::Type, "Expected vector")),
    }
}
fn bytevector<'a>(vm: &'a Vm, v: &Value) -> Result<&'a [u8]> {
    match vm.heap.get(v)? {
        Object::Bytevector(xs, _) => Ok(xs),
        _ => Err(err(ErrorKind::Type, "Expected bytevector")),
    }
}
fn mutable(m: bool) -> Result<()> {
    if m {
        Ok(())
    } else {
        Err(err(ErrorKind::Assertion, "Mutation of immutable literal"))
    }
}
pub(crate) fn eqv(vm: &Vm, a: &Value, b: &Value) -> Result<bool> {
    if identity(vm, a, b)? {
        return Ok(true);
    }
    Ok(match (vm.heap.get_optional(a), vm.heap.get_optional(b)) {
        (Some(Object::Number(x)), Some(Object::Number(y))) => {
            crate::runtime_costs::equivalent(vm, x, y)?
        }
        _ => false,
    })
}
fn identity(vm: &Vm, a: &Value, b: &Value) -> Result<bool> {
    if let (Value::Symbol(x), Value::Symbol(y)) = (a, b) {
        let mut offset = 0;
        loop {
            if let Some(result) = scalar_equality::symbol_step(vm, x, y, &mut offset)? {
                return Ok(result);
            }
        }
    }
    vm.charge_work(1)?;
    Ok(match (vm.heap.get_optional(a), vm.heap.get_optional(b)) {
        (Some(Object::HostReference(x)), Some(Object::HostReference(y))) => x == y,
        _ => a == b,
    })
}
#[cfg(test)]
pub(crate) fn equal(vm: &Vm, a: &Value, b: &Value) -> Result<bool> {
    structural_equality::StructuralEquality::direct(vm, a, b)
}
fn relation(name: &str, order: Option<Ordering>) -> bool {
    match name {
        "=" | "string=?" | "string-ci=?" | "char=?" | "char-ci=?" => order == Some(Ordering::Equal),
        "<" | "string<?" | "string-ci<?" | "char<?" | "char-ci<?" => order == Some(Ordering::Less),
        ">" | "string>?" | "string-ci>?" | "char>?" | "char-ci>?" => {
            order == Some(Ordering::Greater)
        }
        "<=" | "string<=?" | "string-ci<=?" | "char<=?" | "char-ci<=?" => {
            matches!(order, Some(Ordering::Less | Ordering::Equal))
        }
        _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn call(vm: &mut Vm, name: &str, mut a: Bundle) -> Result<Action> {
    // Synchronous internal helpers and existing unit tests own their arguments.
    call_retained(vm, name, &mut a)
}

fn arithmetic(vm: &mut Vm, name: &str, a: &[Value]) -> Result<Action> {
    arity(
        a,
        if name == "-" || name == "/" { 1 } else { 0 },
        usize::MAX,
    )?;
    let op = name.chars().next().unwrap();
    let mut ns = crate::numeric::collect_operands(vm, a, |vm, v| vm.number(v))?;
    let outcome = (|| {
        if ns.len() == 1 && matches!(name, "+" | "*") {
            return Action::return_values([a[0].clone()]);
        }
        if name == "-" && ns.len() == 1 {
            let n = ns.remove(0);
            return Action::return_values([vm.num(n.negated())?]);
        }
        let mut result = if name == "+" && ns.is_empty() {
            Number::integer(0)
        } else if ns.is_empty() || (name == "/" && ns.len() == 1) {
            Number::one()
        } else {
            ns.remove(0)
        };
        let wide_division = op == '/'
            && crate::native_work::ArithmeticFold::wide_integer(&result)
            && ns
                .iter()
                .any(crate::native_work::ArithmeticFold::wide_integer);
        if (ns.len() > 64 || wide_division) && vm.is_running() {
            return crate::numeric::run_work(
                vm,
                crate::native_work::NativeWork::ArithmeticFold(
                    crate::native_work::ArithmeticFold::new(result, core::mem::take(&mut ns), op),
                ),
            );
        }
        for n in ns.drain(..) {
            result = crate::runtime_costs::integers(vm, &[&result, &n], || {
                result.calculate(&n, op, vm.limits.exact_bits())
            })?;
        }
        Action::return_values([vm.num(result)?])
    })();
    crate::numeric::operands::Operand::retain(vm, ns);
    outcome
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, a: &mut Bundle) -> Result<Action> {
    let value = match name {
        "+" | "-" | "*" | "/" => return arithmetic(vm, name, a),
        "=" => return numeric_comparison::start(vm, "=", core::mem::take(a)),
        "<" => return numeric_comparison::start(vm, "<", core::mem::take(a)),
        ">" => return numeric_comparison::start(vm, ">", core::mem::take(a)),
        "<=" => return numeric_comparison::start(vm, "<=", core::mem::take(a)),
        ">=" => return numeric_comparison::start(vm, ">=", core::mem::take(a)),
        "number?" | "complex?" | "real?" | "rational?" | "integer?" | "exact?" | "inexact?" => {
            arity(a, 1, 1)?;
            let n = vm.number_optional(&a[0]);
            let yes = match name {
                "number?" | "complex?" => n.is_some(),
                "real?" => n.is_some_and(|n| !matches!(n, Number::Complex(_))),
                "rational?" => n.is_some_and(|n| {
                    !matches!(n, Number::Complex(_)) && (n.is_exact() || n.as_f64().is_finite())
                }),
                "integer?" => n.is_some_and(|n| match n {
                    Number::Exact(v) => v.is_integer(),
                    Number::Inexact(v) => v.is_finite() && *v % 1.0 == 0.0,
                    Number::Complex(_) => false,
                }),
                "exact?" => vm.number_ref(&a[0])?.is_exact(),
                _ => !vm.number_ref(&a[0])?.is_exact(),
            };
            Value::Boolean(yes)
        }
        "zero?" | "positive?" | "negative?" => {
            arity(a, 1, 1)?;
            let n = vm.number(&a[0])?;
            if name != "zero?" {
                n.real()?;
            }
            Value::Boolean(match name {
                "zero?" => n.is_zero(),
                "positive?" => {
                    crate::runtime_costs::compare(vm, &n, &Number::integer(0))?
                        == Some(Ordering::Greater)
                }
                _ => {
                    crate::runtime_costs::compare(vm, &n, &Number::integer(0))?
                        == Some(Ordering::Less)
                }
            })
        }
        "odd?" | "even?" => {
            arity(a, 1, 1)?;
            let n = vm.number_ref(&a[0])?.real()?;
            let odd = match n {
                Number::Inexact(x) if x.is_finite() && x % 1.0 == 0.0 => x % 2.0 != 0.0,
                n => n.integer_ref()?.magnitude().bit(0),
            };
            Value::Boolean(odd == (name == "odd?"))
        }
        "abs" => {
            arity(a, 1, 1)?;
            let n = vm.number(&a[0])?;
            match &n {
                Number::Inexact(x) => vm.num(Number::Inexact(x.abs()))?,
                Number::Exact(x) if x.is_negative() => vm.num(n.negated())?,
                Number::Exact(_) => a[0].clone(),
                Number::Complex(_) => {
                    return Err(err(ErrorKind::Assertion, "Expected real number"));
                }
            }
        }
        "min" => return extrema::start(vm, "min", core::mem::take(a)),
        "max" => return extrema::start(vm, "max", core::mem::take(a)),
        "exact" | "inexact->exact" | "inexact" | "exact->inexact" => {
            arity(a, 1, 1)?;
            let n = vm.number(&a[0])?;
            let exact = matches!(name, "exact" | "inexact->exact");
            let n = if n.is_exact() == exact {
                n
            } else {
                n.converted(exact)?
            };
            vm.num(n)?
        }
        "numerator" | "denominator" => {
            arity(a, 1, 1)?;
            let n = vm.number(&a[0])?;
            n.real()?;
            let numerator = name == "numerator";
            let component = match n {
                Number::Exact(r) => {
                    let (top, bottom) = r.into_raw();
                    Number::Exact(BigRational::from_integer(if numerator {
                        top
                    } else {
                        bottom
                    }))
                }
                Number::Inexact(x) if x.is_finite() => {
                    Number::Inexact(crate::binary_float::rational_part(x, numerator))
                }
                Number::Inexact(_) => {
                    return Err(err(ErrorKind::Assertion, "Expected finite rational"));
                }
                Number::Complex(_) => unreachable!(),
            };
            vm.num(component)?
        }
        "quotient" | "remainder" | "modulo" => {
            arity(a, 2, 2)?;
            let ns = [vm.number(&a[0])?, vm.number(&a[1])?];
            let inexact = ns.iter().any(|n| matches!(n, Number::Inexact(_)));
            let integer = |n: &Number| match n {
                Number::Inexact(v) if v.is_finite() && v % 1.0 == 0.0 => {
                    Ok(BigRational::from_float(*v).unwrap().to_integer())
                }
                n => n.as_integer(),
            };
            let x = integer(&ns[0])?;
            let y = integer(&ns[1])?;
            if y.is_zero() {
                return Err(err(ErrorKind::Assertion, "Integer division by zero"));
            }
            crate::runtime_costs::bigints(vm, &[&x, &y], || Ok(()))?;
            let result = if name == "quotient" {
                x / y
            } else {
                let r = x % &y;
                if name == "modulo" && !r.is_zero() && r.is_negative() != y.is_negative() {
                    r + y
                } else {
                    r
                }
            };
            let n = Number::Exact(BigRational::from_integer(result));
            if inexact && !n.as_f64().is_finite() {
                return Err(err(
                    ErrorKind::Unsupported,
                    "Result exceeds finite inexact integer range",
                ));
            }
            vm.num(if inexact {
                Number::Inexact(n.as_f64())
            } else {
                n
            })?
        }
        "number->string" => {
            arity(a, 1, 3)?;
            let n = vm.number_ref(&a[0])?;
            let radix = numeric_radix(vm, a)?;
            crate::runtime_costs::integers(vm, &[n], || Ok(()))?;
            let precision = if a.len() == 3 {
                if radix != 10 || n.is_exact() {
                    return Err(err(
                        ErrorKind::Assertion,
                        "Precision requires an inexact number and decimal radix",
                    ));
                }
                let precision = vm.number_ref(&a[2])?.integer_ref()?;
                if !precision.is_positive() {
                    return Err(err(ErrorKind::Assertion, "Invalid precision"));
                }
                Some(precision)
            } else {
                None
            };
            if n.has_unrepresentable_nan() {
                return Err(err(
                    ErrorKind::Restriction,
                    "NaN payload has no external number representation",
                ));
            }
            let precision = match precision {
                Some(requested) if n.needs_precision_suffix() => {
                    crate::runtime_costs::bigints(vm, &[requested], || Ok(()))?;
                    if let Some(width) = requested.to_u32() {
                        Some(width)
                    } else {
                        let mut work =
                            crate::number_text::DecimalText::precision(vm, &a[0], requested)?;
                        if vm.is_running() {
                            return Ok(Action::Work(crate::native_work::PendingWork::DecimalText(
                                work,
                            )));
                        }
                        loop {
                            if let Some(value) = work.advance(vm)? {
                                return Action::return_values([value]);
                            }
                        }
                    }
                }
                _ => None,
            };
            if radix == 10 && vm.is_running() {
                if let Number::Exact(number) = n {
                    if number.numer().bits().max(number.denom().bits()) > 4096 {
                        let work = crate::number_text::DecimalText::new(vm, number, &a[0])?;
                        return Ok(Action::Work(crate::native_work::PendingWork::DecimalText(
                            work,
                        )));
                    }
                }
            }
            if radix != 10 && vm.is_running() {
                if let Some(work) = crate::number_text::RadixText::for_wide_exact(&a[0], n, radix)?
                {
                    return Ok(Action::Work(crate::native_work::PendingWork::RadixText(
                        work,
                    )));
                }
            }
            let text = n.write_checked(radix, precision, &mut |work, allocation| {
                crate::runtime_costs::reserve(vm, work, allocation)
            })?;
            let mut chars = Vec::new();
            chars
                .try_reserve_exact(text.len())
                .map_err(|_| Error::allocation_failed("Number string allocation failed"))?;
            chars.extend(text.bytes().map(char::from));
            vm.heap.alloc(Object::String(chars, true))?
        }
        "string->number" => {
            arity(a, 1, 2)?;
            let radix = numeric_radix(vm, a)?;
            let Object::String(chars, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            let mut bytes = 0usize;
            for block in chars.chunks(256) {
                vm.charge_work(block.len() as u64)?;
                bytes += block.iter().map(|c| c.len_utf8()).sum::<usize>();
            }
            crate::runtime_costs::reserve(vm, chars.len() as u64, 16 + bytes as u64)?;
            let mut s = String::new();
            s.try_reserve_exact(bytes)
                .map_err(|_| Error::allocation_failed("Numeric input buffer allocation failed"))?;
            for block in chars.chunks(256) {
                vm.charge_work(0)?;
                s.extend(block);
            }
            match Number::parse_radix_with_resources(
                &s,
                vm.limits.exact_bits(),
                radix,
                vm.heap.budget.as_ref(),
                Some(&vm.cancellation),
            ) {
                Ok(Some(n)) => vm.num(n)?,
                Ok(None) => Value::Boolean(false),
                Err(e) if matches!(e.kind, ErrorKind::Reader | ErrorKind::Restriction) => {
                    Value::Boolean(false)
                }
                Err(e) => return Err(e),
            }
        }
        "not" => {
            arity(a, 1, 1)?;
            Value::Boolean(!a[0].truth())
        }
        "boolean?" | "symbol?" | "char?" | "string?" | "pair?" | "vector?" | "bytevector?"
        | "procedure?" | "null?" => {
            arity(a, 1, 1)?;
            let v = &a[0];
            Value::Boolean(match name {
                "boolean?" => matches!(v, Value::Boolean(_)),
                "symbol?" => matches!(v, Value::Symbol(_)),
                "char?" => matches!(v, Value::Character(_)),
                "null?" => *v == Value::Nil,
                "string?" => matches!(vm.heap.get(v), Ok(Object::String(..))),
                "pair?" => vm.heap.get_optional(v).is_some_and(Object::is_pair),
                "vector?" => matches!(vm.heap.get(v), Ok(Object::Vector(..))),
                "bytevector?" => matches!(vm.heap.get(v), Ok(Object::Bytevector(..))),
                _ => is_procedure(vm, v),
            })
        }
        "eq?" | "eqv?" | "equal?" => {
            arity(a, 2, 2)?;
            if name == "equal?" {
                return structural_equality::StructuralEquality::start(
                    vm,
                    a[0].clone(),
                    a[1].clone(),
                );
            }
            Value::Boolean(if name == "eq?" {
                identity(vm, &a[0], &a[1])?
            } else {
                eqv(vm, &a[0], &a[1])?
            })
        }
        "boolean=?" => return scalar_equality::start(vm, "boolean=?", core::mem::take(a)),
        "symbol=?" => return scalar_equality::start(vm, "symbol=?", core::mem::take(a)),
        "symbol->string" => {
            arity(a, 1, 1)?;
            let Value::Symbol(s) = &a[0] else {
                return Err(err(ErrorKind::Type, "Expected symbol"));
            };
            return symbol_text::SymbolText::start(vm, s.clone());
        }
        "string->symbol" => {
            arity(a, 1, 1)?;
            let Object::String(chars, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            vm.charge_work(chars.len() as u64)?;
            let (mut bytes, mut utf16_units) = (0usize, 0usize);
            for c in chars {
                bytes += c.len_utf8();
                utf16_units += c.len_utf16();
            }
            vm.reserve_symbol_storage(utf16_units, bytes)?;
            let mut name = String::new();
            name.try_reserve_exact(bytes)
                .map_err(|_| Error::allocation_failed("Symbol spelling allocation failed"))?;
            name.extend(chars);
            Value::symbol(&name)?
        }
        "cons" => {
            arity(a, 2, 2)?;
            vm.heap
                .alloc(Object::Pair(a[0].clone(), a[1].clone(), true))?
        }
        "car" | "cdr" => {
            arity(a, 1, 1)?;
            let (x, y, _) = pair(vm, &a[0])?;
            if name == "car" { x } else { y }
        }
        _ if (4..=6).contains(&name.len())
            && name.starts_with('c')
            && name.ends_with('r')
            && name[1..name.len() - 1]
                .bytes()
                .all(|c| c == b'a' || c == b'd') =>
        {
            arity(a, 1, 1)?;
            let mut v = a[0].clone();
            for c in name[1..name.len() - 1].chars().rev() {
                let (x, y, _) = pair(vm, &v)?;
                v = if c == 'a' { x } else { y };
            }
            v
        }
        "set-car!" | "set-cdr!" => {
            arity(a, 2, 2)?;
            let (mut x, mut y, m) = pair(vm, &a[0])?;
            mutable(m)?;
            if name == "set-car!" {
                x = a[1].clone();
            } else {
                y = a[1].clone();
            }
            vm.heap.replace(&a[0], Object::Pair(x, y, m))?;
            Value::Unspecified
        }
        "list" => vm.list(a, Value::Nil, true)?,
        "length" | "list?" => {
            arity(a, 1, 1)?;
            return list_shape::ListShape::start(vm, a[0].clone(), name == "list?");
        }
        "append" => return list_append::ListAppend::start(vm, core::mem::take(a)),
        "reverse" => {
            arity(a, 1, 1)?;
            return list_copy::ListCopy::reverse(vm, a[0].clone());
        }
        "memq" | "memv" | "member" | "assq" | "assv" | "assoc" => {
            arity(a, 2, 2)?;
            return list_search::ListSearch::start(vm, name, a[0].clone(), a[1].clone());
        }
        "list-tail" | "list-ref" => {
            arity(a, 2, 2)?;
            return list_index::ListIndex::start(
                vm,
                a[0].clone(),
                a[1].clone(),
                name == "list-ref",
            );
        }
        "vector" => vm.heap.alloc_vector(a, true)?,
        "make-vector" => {
            arity(a, 1, 2)?;
            let n = bounded_length(vm, &a[0])?;
            return ContainerFill::vector(vm, n, a.get(1).cloned().unwrap_or(Value::Unspecified));
        }
        "vector-length" => {
            arity(a, 1, 1)?;
            let Object::Vector(xs, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected vector"));
            };
            let n = xs.len();
            vm.num(Number::integer(n as i64))?
        }
        "vector-ref" => {
            arity(a, 2, 2)?;
            let Object::Vector(xs, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected vector"));
            };
            let n = index(vm, &a[1], xs.len())?;
            xs.get(n)
                .cloned()
                .ok_or_else(|| err(ErrorKind::Range, "Vector index out of range"))?
        }
        "vector-set!" => {
            arity(a, 3, 3)?;
            let Object::Vector(values, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected vector"));
            };
            mutable(*m)?;
            let n = index(vm, &a[1], values.len())?;
            if n == values.len() {
                return Err(err(ErrorKind::Range, "Vector index out of range"));
            }
            vm.heap.set_vector_element(&a[0], n, a[2].clone())?;
            Value::Unspecified
        }
        "vector-fill!" => {
            arity(a, 2, 2)?;
            let Object::Vector(xs, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected vector"));
            };
            mutable(*m)?;
            for _ in 0..xs.len() {
                vm.charge_work(1)?;
            }
            vm.heap.writable_vector(&a[0])?.fill(a[1].clone());
            Value::Unspecified
        }
        "vector->list" => {
            arity(a, 1, 1)?;
            return sequence_list::SequenceList::start(
                vm,
                sequence_list::Source::Vector,
                a[0].clone(),
            );
        }
        "list->vector" => {
            arity(a, 1, 1)?;
            return list_copy::ListCopy::vector(vm, a[0].clone());
        }
        "string" => return string_constructor::StringConstructor::start(vm, a),
        "make-string" => {
            arity(a, 1, 2)?;
            let n = bounded_length(vm, &a[0])?;
            let c = a.get(1).map(character).transpose()?.unwrap_or('\0');
            return ContainerFill::string(vm, n, c);
        }
        "string-length" => {
            arity(a, 1, 1)?;
            let Object::String(s, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            let n = s.len();
            vm.num(Number::integer(n as i64))?
        }
        "string-ref" => {
            arity(a, 2, 2)?;
            let Object::String(s, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            let n = index(vm, &a[1], s.len())?;
            Value::Character(
                *s.get(n)
                    .ok_or_else(|| err(ErrorKind::Range, "String index out of range"))?,
            )
        }
        "string-set!" => {
            arity(a, 3, 3)?;
            let Object::String(chars, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            mutable(*m)?;
            let n = index(vm, &a[1], chars.len())?;
            vm.heap.set_string_character(&a[0], n, character(&a[2])?)?;
            Value::Unspecified
        }
        "string-fill!" => {
            arity(a, 2, 2)?;
            let Object::String(s, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected string"));
            };
            mutable(*m)?;
            let fill = character(&a[1])?;
            for _ in 0..s.len() {
                vm.charge_work(1)?;
            }
            vm.heap.writable_chars(&a[0])?.fill(fill);
            Value::Unspecified
        }
        "substring" | "string-copy" => {
            let count = if name == "substring" { 3 } else { 1 };
            arity(a, count, count)?;
            let length = string(vm, &a[0])?.len();
            let (primitive, range) = if name == "substring" {
                let start = index(vm, &a[1], length)?;
                let end = index(vm, &a[2], length)?;
                if start > end {
                    return Err(err(ErrorKind::Range, "Reversed substring range"));
                }
                ("substring", start..end)
            } else {
                ("string-copy", 0..length)
            };
            return string_copy::StringCopy::start(vm, a[0].clone(), primitive, range);
        }
        "string-append" => return string_append::StringAppend::start(vm, core::mem::take(a)),
        "string->list" => {
            arity(a, 1, 1)?;
            return sequence_list::SequenceList::start(
                vm,
                sequence_list::Source::String,
                a[0].clone(),
            );
        }
        "list->string" => {
            arity(a, 1, 1)?;
            return list_conversion::ListConversion::start(
                vm,
                a[0].clone(),
                list_conversion::Output::String(Vec::new()),
            );
        }
        "string=?" => return string_comparison::start(vm, "string=?", core::mem::take(a)),
        "string<?" => return string_comparison::start(vm, "string<?", core::mem::take(a)),
        "string>?" => return string_comparison::start(vm, "string>?", core::mem::take(a)),
        "string<=?" => return string_comparison::start(vm, "string<=?", core::mem::take(a)),
        "string>=?" => return string_comparison::start(vm, "string>=?", core::mem::take(a)),
        "char=?" => return character_comparison::start(vm, "char=?", core::mem::take(a)),
        "char<?" => return character_comparison::start(vm, "char<?", core::mem::take(a)),
        "char>?" => return character_comparison::start(vm, "char>?", core::mem::take(a)),
        "char<=?" => return character_comparison::start(vm, "char<=?", core::mem::take(a)),
        "char>=?" => return character_comparison::start(vm, "char>=?", core::mem::take(a)),
        "char->integer" => {
            arity(a, 1, 1)?;
            vm.num(Number::integer(character(&a[0])? as i64))?
        }
        "integer->char" => {
            arity(a, 1, 1)?;
            let n = index(vm, &a[0], 0x10ffff)?;
            Value::Character(
                char::from_u32(n as u32)
                    .ok_or_else(|| err(ErrorKind::Range, "Invalid Unicode scalar"))?,
            )
        }
        "make-bytevector" => {
            arity(a, 1, 2)?;
            let n = bounded_length(vm, &a[0])?;
            let fill = if let Some(v) = a.get(1) {
                let n = exact_int(vm, v)?
                    .to_i16()
                    .filter(|n| (-128..=255).contains(n))
                    .ok_or_else(|| err(ErrorKind::Range, "Invalid byte fill"))?;
                n as u8
            } else {
                0
            };
            return ContainerFill::bytevector(vm, n, fill);
        }
        "bytevector-length" => {
            arity(a, 1, 1)?;
            let Object::Bytevector(xs, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected bytevector"));
            };
            let n = xs.len();
            vm.num(Number::integer(n as i64))?
        }
        "bytevector-u8-ref" => {
            arity(a, 2, 2)?;
            let Object::Bytevector(xs, _) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected bytevector"));
            };
            let n = collection_index(vm, &a[1])?;
            let byte = *xs
                .get(n)
                .ok_or_else(|| err(ErrorKind::Range, "Bytevector index out of range"))?;
            vm.num(Number::integer(byte.into()))?
        }
        "bytevector-u8-set!" => {
            arity(a, 3, 3)?;
            let Object::Bytevector(_, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected bytevector"));
            };
            let m = *m;
            let n = collection_index(vm, &a[1])?;
            let value = exact_int(vm, &a[2])?
                .to_i32()
                .ok_or_else(|| err(ErrorKind::Numeric, "Integer outside 32-bit range"))?;
            mutable(m)?;
            let byte =
                u8::try_from(value).map_err(|_| err(ErrorKind::Assertion, "Expected octet"))?;
            vm.heap.set_bytevector_octet(&a[0], n, byte)?;
            Value::Unspecified
        }
        "bytevector-fill!" => {
            arity(a, 2, 2)?;
            let Object::Bytevector(xs, m) = vm.heap.get(&a[0])? else {
                return Err(err(ErrorKind::Type, "Expected bytevector"));
            };
            let b = exact_int(vm, &a[1])?
                .to_i16()
                .filter(|n| (-128..=255).contains(n))
                .ok_or_else(|| err(ErrorKind::Assertion, "Invalid byte fill"))?;
            mutable(*m)?;
            for _ in 0..xs.len() {
                vm.charge_work(1)?;
            }
            vm.heap.writable_bytes(&a[0])?.fill(b as u8);
            Value::Unspecified
        }
        "bytevector-copy" => {
            arity(a, 1, 1)?;
            return bytevector_copy::BytevectorCopy::start(vm, a[0].clone());
        }
        "u8-list->bytevector" => {
            arity(a, 1, 1)?;
            return list_conversion::ListConversion::start(
                vm,
                a[0].clone(),
                list_conversion::Output::Bytes(Vec::new()),
            );
        }
        "bytevector->u8-list" => {
            arity(a, 1, 1)?;
            return sequence_list::SequenceList::start(
                vm,
                sequence_list::Source::Bytevector,
                a[0].clone(),
            );
        }
        "values" => return Ok(Action::Return(core::mem::take(a))),
        "apply" => {
            arity(a, 2, usize::MAX)?;
            vm.charge_work((a.len() - 2) as u64)?;
            return list_apply::ListApply::start(vm, core::mem::take(a));
        }
        "call-with-values" => {
            arity(a, 2, 2)?;
            return Ok(Action::Values(a[0].clone(), a[1].clone()));
        }
        "call/cc" | "call-with-current-continuation" => {
            arity(a, 1, 1)?;
            return Ok(Action::Capture(a[0].clone()));
        }
        "dynamic-wind" => {
            arity(a, 3, 3)?;
            return Ok(Action::Wind(a[0].clone(), a[1].clone(), a[2].clone()));
        }
        "with-exception-handler" => {
            arity(a, 2, 2)?;
            for proc in a.iter() {
                check_procedure(vm, proc)?;
            }
            return Ok(Action::WithHandler(a[0].clone(), a[1].clone()));
        }
        "raise" | "raise-continuable" => {
            arity(a, 1, 1)?;
            return Ok(Action::Raise(a[0].clone(), name == "raise-continuable"));
        }
        "display" | "write" => {
            arity(a, 1, 2)?;
            let text = vm.render_for_port(&a[0], name == "display")?;
            return crate::ports::write_text(vm, a.get(1).cloned(), &text);
        }
        "newline" => {
            arity(a, 0, 1)?;
            return crate::ports::write_text(vm, a.first().cloned(), "\n");
        }
        "write-char" => {
            arity(a, 1, 2)?;
            let mut buffer = [0; 4];
            let text = character(&a[0])?.encode_utf8(&mut buffer);
            return crate::ports::write_text(vm, a.get(1).cloned(), text);
        }
        "exit" => {
            arity(a, 0, 1)?;
            let code = match a.first() {
                Some(Value::Boolean(false)) => 1,
                Some(value) => match vm.heap.get(value) {
                    Ok(Object::Number(Number::Exact(n))) if n.is_integer() => {
                        // The host receives the low 32 bits of the exact integer.
                        let integer = n.numer();
                        let low = integer.iter_u32_digits().next().unwrap_or(0) as i32;
                        if integer.is_negative() {
                            low.wrapping_neg()
                        } else {
                            low
                        }
                    }
                    _ => 0,
                },
                None => 0,
            };
            return Ok(Action::Exit(code));
        }
        "%standard-failure" => {
            arity(a, 2, 2)?;
            let chars = string(vm, &a[1])?;
            let mut text = alloc::string::String::new();
            let bytes = chars.iter().map(|ch| ch.len_utf8()).sum();
            if text.try_reserve_exact(bytes).is_err() {
                let mut error = Error::from_message(ErrorKind::Assertion, text);
                error.diagnostic_allocation_failed = true;
                return Err(error);
            }
            text.extend(chars.iter().copied());
            return Err(Error::from_message(ErrorKind::Assertion, text));
        }
        "assertion-violation" | "error" => {
            arity(a, 2, usize::MAX)?;
            if !matches!(&a[0], Value::Boolean(false) | Value::Symbol(_))
                && !matches!(vm.heap.get(&a[0]), Ok(Object::String(..)))
            {
                return Err(err(ErrorKind::Type, "Invalid who"));
            }
            return failure_condition::FailureCondition::start(vm, name, a);
        }
        _ if crate::syntax::NAMES.contains(&name) || crate::syntax::INTERNAL.contains(&name) => {
            return crate::syntax::call_retained(vm, name, a);
        }
        _ if crate::codecs::NAMES.contains(&name) => {
            return crate::codecs::call_retained(vm, name, a);
        }
        _ if crate::custom_ports::INTERNAL.contains(&name) => {
            return crate::custom_ports::call_retained(vm, name, a);
        }
        #[cfg(feature = "std")]
        "%owned-read" | "%owned-write" => return vm.owned_call(name, a),
        _ if crate::ports::NAMES.contains(&name) || crate::ports::INTERNAL.contains(&name) => {
            return crate::ports::call_retained(vm, name, a);
        }
        _ if crate::hashtables::NAMES.contains(&name)
            || crate::hashtables::INTERNAL.contains(&name) =>
        {
            return crate::hashtables::dispatch_retained(vm, name, a);
        }
        _ if crate::unicode::NAMES.contains(&name) => {
            return crate::unicode::call_retained(vm, name, a);
        }
        _ if crate::files::NAMES.contains(&name) || crate::files::INTERNAL.contains(&name) => {
            return crate::files::call_retained(vm, name, a);
        }
        _ if crate::programs::NAMES.contains(&name) => {
            return crate::programs::call_retained(vm, a);
        }
        _ if crate::evaluation::NAMES.contains(&name) => {
            return crate::evaluation::call_retained(vm, name, a);
        }
        _ if crate::complex::NAMES.contains(&name) => {
            return crate::complex::call_retained(vm, name, a);
        }
        _ if crate::flonums::NAMES.contains(&name) => {
            return crate::flonums::call_retained(vm, name, a);
        }
        _ if crate::promises::INTERNAL.contains(&name) => {
            crate::promises::call_retained(vm, name, a)?
        }
        _ if crate::numeric::NAMES.contains(&name) => {
            return crate::numeric::call_retained(vm, name, a);
        }
        _ if crate::integers::NAMES.contains(&name) => {
            return crate::integers::call_retained(vm, name, a);
        }
        "%enum-create" => {
            let work = crate::enumerations::Construct::new(vm, a)?;
            return vm
                .start_native_work(crate::native_work::PendingWork::EnumConstruct(work), true);
        }
        "enum-set-subset?" | "enum-set=?" | "enum-set-projection" => {
            let search = crate::enumerations::Search::new(vm, name, a)?;
            return vm.start_native_work(crate::native_work::PendingWork::EnumSearch(search), true);
        }
        _ if crate::enumerations::NAMES.contains(&name)
            || crate::enumerations::INTERNAL.contains(&name) =>
        {
            crate::enumerations::call_retained(vm, name, a)?
        }
        _ if crate::bytevectors::NAMES.contains(&name) => {
            return crate::bytevectors::call_retained(vm, name, a);
        }
        "simple-conditions" => return crate::conditions::simple_conditions(vm, a),
        _ if crate::conditions::names().any(|n| n == name) => {
            return crate::conditions::call(vm, name, a);
        }
        _ if crate::records::NAMES.contains(&name) || crate::records::INTERNAL.contains(&name) => {
            return crate::records::call_retained(vm, name, a);
        }
        _ if crate::stdlib::EXPORTS.contains(&name) || name == "%file-options" => {
            return Ok(Action::Apply(
                vm.standard_procedure(name)?,
                core::mem::take(a),
            ));
        }
        _ => return Err(err(ErrorKind::Unsupported, "Primitive not implemented")),
    };
    Action::return_values([value])
}

fn numeric_radix(vm: &Vm, a: &[Value]) -> Result<u32> {
    if a.len() < 2 {
        return Ok(10);
    }
    exact_int(vm, &a[1])?
        .to_u32()
        .filter(|n| matches!(n, 2 | 8 | 10 | 16))
        .ok_or_else(|| err(ErrorKind::Assertion, "Expected radix 2, 8, 10 or 16"))
}
pub(crate) fn is_procedure(vm: &Vm, value: &Value) -> bool {
    matches!(
        value,
        Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_)
    ) || matches!(
        vm.heap.get_optional(value),
        Some(
            Object::Closure { .. }
                | Object::CaseClosure(_)
                | Object::Continuation(_)
                | Object::Native(_)
        )
    )
}

pub(crate) fn check_procedure(vm: &Vm, value: &Value) -> Result<()> {
    if is_procedure(vm, value) {
        Ok(())
    } else {
        Err(err(ErrorKind::Type, "Expected procedure"))
    }
}

#[cfg(test)]
mod list_restart_tests;
