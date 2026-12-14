use super::Bundle;
use crate::{Error, ErrorKind, Result, Vm, gc_work::TraceSink, heap::Value};

pub(crate) const CHUNK: usize = 64;
const LIST_LIMIT: usize = 1_048_576;

#[derive(Clone, Copy)]
enum Cycle {
    Searching {
        fast: usize,
    },
    Linear,
    Locating {
        left: usize,
        right: usize,
        prefix: usize,
    },
    Located {
        entry: usize,
        prefix: usize,
    },
}

pub(crate) struct ListSpine {
    input: Value,
    tail: Value,
    length: usize,
    cycle: Cycle,
}

fn next_slot(vm: &Vm, slot: usize) -> Option<usize> {
    match vm.heap.pair_fields(&Value::Object(slot)) {
        Some((_, Value::Object(next), _)) => Some(next),
        _ => None,
    }
}

impl ListSpine {
    pub(crate) fn new(tail: Value) -> Self {
        let cycle = match tail {
            Value::Object(head) => Cycle::Searching { fast: head },
            _ => Cycle::Linear,
        };
        Self {
            input: tail.clone(),
            tail,
            length: 0,
            cycle,
        }
    }

    pub(crate) fn length(&self) -> usize {
        self.length
    }

    pub(crate) fn head(&self) -> &Value {
        &self.input
    }

    pub(crate) fn roots(&self, sink: &mut impl TraceSink<Value>) {
        if let Value::Object(slot) = self.input {
            sink.push(Value::Object(slot));
        }
        if let Value::Object(slot) = self.tail {
            sink.push(Value::Object(slot));
        }
        match self.cycle {
            Cycle::Searching { fast } => sink.push(Value::Object(fast)),
            Cycle::Locating { left, right, .. } => {
                sink.push(Value::Object(left));
                sink.push(Value::Object(right));
            }
            Cycle::Located { entry, .. } => sink.push(Value::Object(entry)),
            Cycle::Linear => {}
        }
    }

    pub(crate) fn restart_after_cdr_write(&mut self) {
        if let Value::Object(head) = self.input {
            self.tail = Value::Object(head);
            self.length = 0;
            self.cycle = Cycle::Searching { fast: head };
        }
    }

    pub(crate) fn visit_chunk(
        &mut self,
        vm: &Vm,
        visit: impl FnMut(&Value) -> Result<()>,
    ) -> Result<bool> {
        let mut remaining = CHUNK;
        self.visit_limited(vm, &mut remaining, visit)
    }

    pub(crate) fn visit_limited(
        &mut self,
        vm: &Vm,
        remaining: &mut usize,
        mut visit: impl FnMut(&Value) -> Result<()>,
    ) -> Result<bool> {
        while *remaining > 0 && self.tail != Value::Nil {
            *remaining -= 1;
            if let Cycle::Locating {
                left,
                right,
                prefix,
            } = self.cycle
            {
                if left != right {
                    vm.charge_work(0)?;
                    self.cycle = match (next_slot(vm, left), next_slot(vm, right)) {
                        (Some(left), Some(right)) => Cycle::Locating {
                            left,
                            right,
                            prefix: prefix + 1,
                        },
                        _ => Cycle::Linear,
                    };
                    continue;
                }
                self.cycle = Cycle::Located {
                    entry: left,
                    prefix,
                };
            }
            vm.charge_work(1)?;
            let Value::Object(slot) = self.tail else {
                return Err(Error::try_message(ErrorKind::Type, "Expected pair"));
            };
            if matches!(self.cycle, Cycle::Located { entry, prefix } if slot == entry && self.length > prefix)
            {
                return Err(Error::try_message(ErrorKind::Type, "Cyclic list"));
            }
            let Some((element, next, _)) = vm.heap.pair_fields(&self.tail) else {
                return Err(Error::try_message(ErrorKind::Type, "Expected proper list"));
            };
            if self.length == LIST_LIMIT {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "List exceeds resource limit",
                ));
            }
            if let Some(budget) = &vm.heap.budget {
                budget.allocate(48)?;
            }
            visit(element)?;
            self.length += 1;
            self.tail = next;
            if let (Cycle::Searching { fast }, Value::Object(head)) = (self.cycle, &self.input) {
                // 相遇时尚未越过首个重复节点。定位环入口后，按原有顺序对每个不同的 pair 计费。
                self.cycle = match next_slot(vm, fast).and_then(|next| next_slot(vm, next)) {
                    Some(fast) if self.tail == Value::Object(fast) => Cycle::Locating {
                        left: *head,
                        right: fast,
                        prefix: 0,
                    },
                    Some(fast) => Cycle::Searching { fast },
                    None => Cycle::Linear,
                };
            }
        }
        Ok(self.tail == Value::Nil)
    }
}

impl ListSpine {
    pub(crate) fn append_chunk(&mut self, vm: &Vm, result: &mut Bundle) -> Result<bool> {
        let mut remaining = CHUNK;
        self.append_limited(vm, result, &mut remaining)
    }

    pub(crate) fn append_limited(
        &mut self,
        vm: &Vm,
        result: &mut Bundle,
        remaining: &mut usize,
    ) -> Result<bool> {
        self.visit_limited(vm, remaining, |element| {
            result
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("List workspace allocation failed"))?;
            result.push(element.clone());
            Ok(())
        })
    }
}

impl Vm {
    pub(crate) fn append_elements(&self, value: &Value, result: &mut Bundle) -> Result<()> {
        let mut spine = ListSpine::new(value.clone());
        while !spine.append_chunk(self, result)? {}
        Ok(())
    }
}
