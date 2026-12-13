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
    restarting: bool,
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
            restarting: false,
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
        self.restarting = !self.elements.is_empty();
        self.tail = self
            .inputs
            .last()
            .expect("append has a final argument")
            .clone();
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        if self.restarting {
            vm.charge_work(0)?;
            self.elements
                .truncate(self.elements.len().saturating_sub(CHUNK));
            self.restarting = !self.elements.is_empty();
            return Ok(None);
        }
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

#[cfg(test)]
mod list_restart_tests {
    use super::*;
    use crate::ErrorKind;
    use triomphe::Arc;
    #[test]
    fn restart_retains_wide_payload_and_drains_bounded_pages_after_cancellation_retry() {
        for width in [65, 4096] {
            let mut vm = Vm::default();
            let symbol = Arc::<str>::from("restart-owned-value");
            let value = || Value::Symbol(symbol.clone());
            let mut work = ListAppend {
                inputs: alloc::vec![Value::Nil, Value::Nil],
                next_input: 0,
                spine: None,
                elements: alloc::vec![value(); width],
                restarting: false,
                tail: Value::Nil,
            };
            let before = Arc::strong_count(&symbol);
            for _ in 0..3 {
                work.restart();
            }
            assert_eq!(
                Arc::strong_count(&symbol),
                before,
                "restart synchronously dropped old payload"
            );
            vm.cancellation.cancel();
            assert_eq!(
                work.advance(&mut vm).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            assert_eq!(Arc::strong_count(&symbol), before);
            vm.cancellation = crate::Cancellation::default();
            let mut rounds = 0;
            while Arc::strong_count(&symbol) > 1 {
                let count = Arc::strong_count(&symbol);
                assert!(work.advance(&mut vm).unwrap().is_none());
                assert!((1..=64).contains(&(count - Arc::strong_count(&symbol))));
                if rounds == 0 {
                    work.restart();
                    work.restart();
                }
                rounds += 1;
                assert!(rounds < 100);
            }
            assert_eq!(rounds, width.div_ceil(64));
            drop(work);
            assert_eq!(Arc::strong_count(&symbol), 1);
        }
    }
}
