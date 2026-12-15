use super::{Action, Bundle, Error, ErrorKind, Result, Value, Vm, arity};
use crate::heap::SymbolName;
use crate::native_work::PendingWork;

enum Phase {
    Validate(usize),
    Compare { pair: usize, offset: usize },
}

pub(crate) struct ScalarEquality {
    pub(crate) name: &'static str,
    pub(crate) args: Bundle,
    phase: Phase,
}

pub(crate) fn symbol_step(
    vm: &Vm,
    left: &SymbolName,
    right: &SymbolName,
    offset: &mut usize,
) -> Result<Option<bool>> {
    if *offset == 0 {
        vm.charge_work(1)?;
        if SymbolName::ptr_eq(left, right) {
            return Ok(Some(true));
        }
        if left.len() != right.len() {
            return Ok(Some(false));
        }
        if left.is_empty() {
            return Ok(Some(true));
        }
    }
    vm.charge_work(1)?;
    let end = *offset + (left.len() - *offset).min(32);
    let equal = left.as_bytes()[*offset..end] == right.as_bytes()[*offset..end];
    *offset = end;
    Ok((!equal || end == left.len()).then_some(equal))
}

pub(super) fn start(vm: &mut Vm, name: &'static str, args: Bundle) -> Result<Action> {
    arity(&args, 2, usize::MAX)?;
    let work = ScalarEquality {
        name,
        args,
        phase: Phase::Validate(0),
    };
    vm.start_native_work(PendingWork::ScalarEquality(work), true)
}

impl ScalarEquality {
    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        for _ in 0..64 {
            match &mut self.phase {
                Phase::Validate(index) => {
                    vm.charge_work(1)?;
                    if !matches!(
                        (self.name, &self.args[*index]),
                        ("boolean=?", Value::Boolean(_)) | ("symbol=?", Value::Symbol(_))
                    ) {
                        return Err(Error::try_message(
                            ErrorKind::Type,
                            "Expected uniform boolean/symbol arguments",
                        ));
                    }
                    *index += 1;
                    if *index == self.args.len() {
                        self.phase = Phase::Compare { pair: 0, offset: 0 };
                    }
                }
                Phase::Compare { pair, offset } => {
                    let result = match (&self.args[*pair], &self.args[*pair + 1]) {
                        (Value::Boolean(left), Value::Boolean(right)) => {
                            vm.charge_work(1)?;
                            Some(left == right)
                        }
                        (Value::Symbol(left), Value::Symbol(right)) => {
                            symbol_step(vm, left, right, offset)?
                        }
                        _ => unreachable!("validated scalar operands"),
                    };
                    match result {
                        Some(false) => return Ok(Some(Value::Boolean(false))),
                        Some(true) => {
                            *pair += 1;
                            *offset = 0;
                            if *pair == self.args.len() - 1 {
                                return Ok(Some(Value::Boolean(true)));
                            }
                        }
                        None => (),
                    }
                }
            }
        }
        Ok(None)
    }
}
