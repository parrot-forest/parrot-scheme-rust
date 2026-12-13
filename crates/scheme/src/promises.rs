use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    vm::Vm,
};
#[cfg(test)]
use alloc::vec::Vec;

pub(crate) const INTERNAL: &[&str] = &[
    "%make-promise",
    "%promise-ready",
    "%promise-value",
    "%promise-thunk",
    "%promise-commit",
];
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Value> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value> {
    let count = if name == "%promise-commit" { 2 } else { 1 };
    if args.len() != count {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Promise argument count mismatch",
        ));
    }
    if name == "%make-promise" {
        crate::primitives::check_procedure(vm, &args[0])?;
        return vm.heap.alloc(Object::Promise {
            thunk: args[0].clone(),
            value: None,
        });
    }
    if !matches!(vm.heap.get(&args[0]), Ok(Object::Promise { .. })) {
        return Err(Error::try_message(ErrorKind::Assertion, "Expected promise"));
    }
    let Object::Promise { thunk, value } = vm.heap.get(&args[0])?.clone() else {
        unreachable!()
    };
    Ok(match name {
        "%promise-ready" => Value::Boolean(value.is_some()),
        "%promise-thunk" => thunk,
        "%promise-value" => {
            value.ok_or_else(|| Error::try_message(ErrorKind::State, "Promise not yet forced"))?
        }
        "%promise-commit" => {
            let result = value.unwrap_or_else(|| args[1].clone());
            vm.heap.replace(
                &args[0],
                Object::Promise {
                    thunk: Value::Unspecified,
                    value: Some(result.clone()),
                },
            )?;
            result
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::Unsupported,
                "Unknown promise operation",
            ));
        }
    })
}
