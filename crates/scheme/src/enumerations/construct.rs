use super::{
    Error, ErrorKind, Object, Result, Value, Vec, Vm, assertion, member_buffer, set, symbols,
};
use crate::primitives::scalar_equality::symbol_step;
use crate::vm::list_spine::{CHUNK, ListSpine};

// The original list is rooted for the whole operation. Traverse it in place,
// so cancellation never has to drop an unbounded list of cloned symbols.
enum Phase {
    Shape(ListSpine),
    Validate,
    Select,
}

pub(crate) struct Construct {
    pub(crate) roots: [Value; 3],
    phase: Phase,
    selected: Vec<bool>,
    remaining: usize,
    index: usize,
    offset: usize,
}

impl Construct {
    pub(crate) fn new(vm: &Vm, args: &[Value]) -> Result<Self> {
        let [set_arg, list] = args else {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Enumeration argument count mismatch",
            ));
        };
        vm.charge_work(0)?;
        let (universe, _) = set(vm, set_arg)?;
        let size = symbols(vm, &universe)?.len();
        let selected = member_buffer(vm, size)?;
        vm.charge_work(size as u64)?;
        Ok(Self {
            roots: [set_arg.clone(), list.clone(), list.clone()],
            phase: Phase::Shape(ListSpine::new(list.clone())),
            selected,
            remaining: 0,
            index: 0,
            offset: 0,
        })
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let (universe, _) = set(vm, &self.roots[0])?;
        let names = symbols(vm, &universe)?;
        if self.selected.len() < names.len() {
            self.selected
                .resize(names.len().min(self.selected.len() + CHUNK), false);
            return Ok(None);
        }
        // Shape errors precede non-symbol errors, which precede unknown names.
        if let Phase::Shape(spine) = &mut self.phase {
            let done = spine.visit_chunk(vm, |_| Ok(())).map_err(|e| {
                if e.kind == ErrorKind::Type {
                    assertion("Expected proper symbol list")
                } else {
                    e
                }
            })?;
            if done {
                self.remaining = spine.length();
                self.phase = Phase::Validate;
            }
            return Ok(None);
        }
        let mut fuel = CHUNK;
        while fuel > 0 {
            let validating = matches!(self.phase, Phase::Validate);
            if self.roots[2] == Value::Nil {
                if self.remaining != 0 {
                    return Err(assertion("Expected proper symbol list"));
                }
                if validating {
                    self.roots[2] = self.roots[1].clone();
                    self.phase = Phase::Select;
                    continue;
                }
                let members = core::mem::take(&mut self.selected);
                return vm
                    .heap
                    .alloc(Object::Enumeration { universe, members })
                    .map(Some);
            }
            let (name, next, _) = vm
                .heap
                .pair_fields(&self.roots[2])
                .ok_or_else(|| assertion("Expected proper symbol list"))?;
            if validating {
                vm.charge_work(1)?;
            }
            let Value::Symbol(x) = name else {
                return Err(assertion("Expected symbol in enumeration list"));
            };
            if validating {
                fuel -= 1;
                self.remaining = self
                    .remaining
                    .checked_sub(1)
                    .ok_or_else(|| assertion("Expected proper symbol list"))?;
            } else {
                loop {
                    if fuel == 0 {
                        return Ok(None);
                    }
                    fuel -= 1;
                    let Some(Value::Symbol(y)) = names.get(self.index) else {
                        return Err(assertion("Symbol outside enumeration universe"));
                    };
                    let Some(equal) = symbol_step(vm, y, x, &mut self.offset)? else {
                        continue;
                    };
                    self.offset = 0;
                    if equal {
                        self.selected[self.index] = true;
                        self.index = 0;
                        break;
                    }
                    self.index += 1;
                }
            }
            self.roots[2] = next;
        }
        Ok(None)
    }
}
