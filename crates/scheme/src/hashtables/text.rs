use super::{Error, ErrorKind, Number, Object, Result, Value, Vec, Vm, add_scalar, assertion};
use crate::{native_work::PendingWork, primitives::Action};

pub(crate) struct TextHash {
    pub(crate) name: &'static str,
    pub(crate) input: Value,
    offset: usize,
    hash: u32,
}

impl TextHash {
    pub(super) fn start(vm: &mut Vm, name: &'static str, args: &mut Vec<Value>) -> Result<Action> {
        if args.len() != 1 {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Hashtable argument count mismatch",
            ));
        }
        let input = args.pop().unwrap();
        if name == "string-ci-hash" {
            let Object::String(s, _) = vm.heap.get(&input)? else {
                return Err(assertion("Expected string"));
            };
            crate::runtime_costs::unicode(vm, s.len(), false, || Ok(()))?;
        }
        let mut state = Self {
            name,
            input,
            offset: 0,
            hash: 0,
        };
        loop {
            if let Some(value) = state.advance(vm)? {
                return Action::return_values([value]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::TextHash(state)));
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        const CHUNK: usize = 64;
        let done = if self.name == "symbol-hash" {
            let Value::Symbol(s) = &self.input else {
                return Err(assertion("Expected symbol"));
            };
            for c in s[self.offset..].chars().take(CHUNK) {
                add_scalar(vm, &mut self.hash, c)?;
                self.offset += c.len_utf8();
            }
            self.offset == s.len()
        } else {
            let Object::String(s, _) = vm.heap.get(&self.input)? else {
                return Err(assertion("Expected string"));
            };
            let end = (self.offset + CHUNK).min(s.len());
            for &c in &s[self.offset..end] {
                if self.name == "string-ci-hash" {
                    if let Some(mapped) = crate::unicode::fold_mapping(c) {
                        for folded in mapped.chars() {
                            add_scalar(vm, &mut self.hash, folded)?;
                        }
                        continue;
                    }
                }
                add_scalar(vm, &mut self.hash, c)?;
            }
            self.offset = end;
            end == s.len()
        };
        if done {
            return vm.num(Number::integer(i64::from(self.hash))).map(Some);
        }
        Ok(None)
    }
}
