use super::{Action, Bundle};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{
    Result, Vm,
    gc_work::TraceSink,
    heap::{Object, Value},
    native_work::PendingWork,
    vm::list_spine::{CHUNK, ListSpine},
};

pub(crate) struct ListAppend {
    inputs: Bundle,
    next_input: usize,
    spine: Option<ListSpine>,
    elements: Bundle,
    tail: Value,
}

impl ListAppend {
    pub(crate) fn retire_step(&mut self) -> bool {
        if !self.inputs.is_empty() {
            self.inputs.pop();
            false
        } else {
            crate::native_work::retire_vector(&mut self.elements)
        }
    }

    pub(super) fn start(vm: &mut Vm, inputs: Bundle) -> Result<Action> {
        let tail = inputs.last().cloned().unwrap_or(Value::Nil);
        if inputs.len() < 2 {
            return Action::return_values([tail]);
        }
        let mut work = Self {
            inputs,
            next_input: 0,
            spine: None,
            elements: Bundle::new(),
            tail,
        };
        loop {
            if let Some(result) = work.advance(vm)? {
                return Action::return_values([result]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::ListAppend(work)));
            }
        }
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        page.slice(&self.inputs);
        if let Some(spine) = &self.spine {
            spine.roots(page);
        }
        page.slice(&self.elements);
        page.push(self.tail.clone());
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        scan.copy(roots, &self.inputs)?;
        if let Some(spine) = &self.spine {
            spine.roots(roots);
        }
        scan.copy(roots, &self.elements)?;
        roots.push(self.tail.clone());
        Ok(())
    }

    pub(crate) fn restart(&mut self) {
        self.next_input = 0;
        self.spine = None;
        self.elements.clear();
        self.tail = self
            .inputs
            .last()
            .expect("append has a final argument")
            .clone();
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let mut remaining = CHUNK;
        let prefix_count = self.inputs.len() - 1;
        while remaining > 0 {
            if let Some(spine) = &mut self.spine {
                if !spine.append_limited(vm, &mut self.elements, &mut remaining)? {
                    return Ok(None);
                }
                self.spine = None;
            } else if self.next_input < prefix_count {
                vm.charge_work(1)?;
                remaining -= 1;
                self.spine = Some(ListSpine::new(self.inputs[self.next_input].clone()));
                self.next_input += 1;
            } else if let Some(element) = self.elements.pop() {
                // All prefix arguments have been validated before allocating any pairs.
                vm.charge_work(1)?;
                self.tail = vm
                    .heap
                    .alloc(Object::Pair(element, self.tail.clone(), true))?;
                remaining -= 1;
            } else {
                return Ok(Some(self.tail.clone()));
            }
        }
        Ok(
            (self.spine.is_none() && self.next_input == prefix_count && self.elements.is_empty())
                .then(|| self.tail.clone()),
        )
    }
}
