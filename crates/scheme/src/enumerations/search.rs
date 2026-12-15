use super::{
    Error, ErrorKind, Object, Result, Value, Vec, Vm, assertion, member_buffer, set, symbols,
};
use crate::primitives::scalar_equality::symbol_step;

pub(crate) struct Search {
    pub(crate) args: [Value; 2],
    pub(crate) name: &'static str,
    outer: usize,
    inner: usize,
    offset: usize,
    selected: Vec<bool>,
}

impl Search {
    pub(crate) fn new(vm: &Vm, name: &str, args: &[Value]) -> Result<Self> {
        let [a, b] = args else {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Enumeration argument count mismatch",
            ));
        };
        vm.charge_work(0)?;
        set(vm, a)?;
        let (_, members) = set(vm, b)?;
        let name = match name {
            "enum-set-subset?" => "enum-set-subset?",
            "enum-set=?" => "enum-set=?",
            "enum-set-projection" => "enum-set-projection",
            _ => unreachable!(),
        };
        let selected = if name == "enum-set-projection" {
            member_buffer(vm, members.len())?
        } else {
            Vec::new()
        };
        Ok(Self {
            args: [a.clone(), b.clone()],
            name,
            outer: 0,
            inner: 0,
            offset: 0,
            selected,
        })
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let (left, a) = set(vm, &self.args[0])?;
        let (right, b) = set(vm, &self.args[1])?;
        let projection = self.name == "enum-set-projection";
        let equality = self.name == "enum-set=?";
        if !projection && (a.len() > b.len() || (equality && a.len() != b.len())) {
            return Ok(Some(Value::Boolean(false)));
        }
        // Projection follows target order. Relations must find every source
        // symbol even if the source set excludes it.
        let (names, other) = if projection {
            (symbols(vm, &right)?, symbols(vm, &left)?)
        } else {
            (symbols(vm, &left)?, symbols(vm, &right)?)
        };
        for _ in 0..64 {
            if self.outer == names.len() {
                break;
            }
            if self.inner == 0 && self.offset == 0 {
                vm.charge_work(1)?;
            }
            let found = if left == right {
                Some(self.outer)
            } else if let Some(candidate) = other.get(self.inner) {
                let (Value::Symbol(x), Value::Symbol(y)) = (&names[self.outer], candidate) else {
                    return Err(assertion("Invalid enumeration universe"));
                };
                let Some(equal) = symbol_step(vm, x, y, &mut self.offset)? else {
                    continue;
                };
                self.offset = 0;
                if !equal {
                    self.inner += 1;
                    if self.inner < other.len() {
                        continue;
                    }
                    None
                } else {
                    Some(self.inner)
                }
            } else {
                None
            };
            if projection {
                self.selected.push(found.is_some_and(|j| a[j]));
            } else {
                let Some(j) = found else {
                    return Ok(Some(Value::Boolean(false)));
                };
                if (a[self.outer] && !b[j]) || (equality && a[self.outer] != b[j]) {
                    return Ok(Some(Value::Boolean(false)));
                }
            }
            self.outer += 1;
            self.inner = 0;
        }
        if self.outer < names.len() {
            return Ok(None);
        }
        if projection {
            let members = core::mem::take(&mut self.selected);
            vm.heap
                .alloc(Object::Enumeration {
                    universe: right,
                    members,
                })
                .map(Some)
        } else {
            Ok(Some(Value::Boolean(true)))
        }
    }
}
