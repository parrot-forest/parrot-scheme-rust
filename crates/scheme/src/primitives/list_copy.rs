use super::{Action, Bundle};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{
    Error, ErrorKind, Result, Vm,
    gc_work::TraceSink,
    heap::{Object, Value},
    native_work::PendingWork,
    vm::list_spine::{CHUNK, ListSpine},
};

enum Target {
    Vector(Bundle),
    Reverse(Value),
}

pub(crate) struct ListCopy {
    spine: ListSpine,
    cursor: Option<Value>,
    restarting: bool,
    target: Target,
}

impl ListCopy {
    pub(crate) fn retire_step(&mut self) -> bool {
        if let Target::Vector(values) = &mut self.target {
            crate::native_work::retire_vector(values)
        } else {
            true
        }
    }

    pub(super) fn vector(vm: &mut Vm, input: Value) -> Result<Action> {
        Self::start(vm, input, Target::Vector(Bundle::new()))
    }

    pub(super) fn reverse(vm: &mut Vm, input: Value) -> Result<Action> {
        Self::start(vm, input, Target::Reverse(Value::Nil))
    }

    fn start(vm: &mut Vm, input: Value, target: Target) -> Result<Action> {
        let work = Self {
            spine: ListSpine::new(input),
            cursor: None,
            restarting: false,
            target,
        };
        vm.start_native_work(PendingWork::ListCopy(work), true)
    }

    pub(crate) fn name(&self) -> &'static str {
        match self.target {
            Target::Vector(_) => "list->vector",
            Target::Reverse(_) => "reverse",
        }
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        self.spine.roots(page);
        if let Some(next) = &self.cursor {
            page.push(next.clone());
        }
        match &self.target {
            Target::Vector(elements) => page.slice(elements),
            Target::Reverse(tail) => page.push(tail.clone()),
        }
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        self.spine.roots(roots);
        if let Some(next) = &self.cursor {
            roots.push(next.clone());
        }
        match &self.target {
            Target::Vector(elements) => scan.copy(roots, elements)?,
            Target::Reverse(tail) => roots.push(tail.clone()),
        }
        Ok(())
    }

    pub(crate) fn restart(&mut self) {
        self.spine.restart_after_cdr_write();
        self.cursor = None;
        match &mut self.target {
            Target::Vector(elements) => self.restarting = elements.capacity() != 0,
            Target::Reverse(tail) => *tail = Value::Nil,
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        if self.restarting {
            vm.charge_work(0)?;
            if let Target::Vector(elements) = &mut self.target {
                // Retain the buffer through repeated host writes; drop only
                // one page before any new validation or result publication.
                elements.truncate(elements.len().saturating_sub(CHUNK));
                self.restarting = !elements.is_empty();
                if !self.restarting {
                    *elements = Bundle::new();
                }
            }
            return Ok(None);
        }
        // 先验证链长与形状。超出语言上限的输入无需申请结果缓冲区。
        if self.cursor.is_none() {
            if !self.spine.visit_chunk(vm, |_| Ok(()))? {
                return Ok(None);
            }
            if let Target::Vector(elements) = &mut self.target {
                elements
                    .try_reserve_exact(self.spine.length())
                    .map_err(|_| Error::allocation_failed("List workspace allocation failed"))?;
            }
            self.cursor = Some(self.spine.head().clone());
            if self.spine.length() > CHUNK {
                return Ok(None);
            }
        }
        let next = self.cursor.as_mut().expect("validated list cursor");
        for _ in 0..CHUNK {
            if *next == Value::Nil {
                break;
            }
            // 向量元素已在验证阶段计费。反转列表还要为每个新 pair 计费。
            vm.charge_work(u64::from(matches!(self.target, Target::Reverse(_))))?;
            let Some((car, cdr, _)) = vm.heap.pair_fields(next) else {
                return Err(Error::try_message(ErrorKind::Type, "Expected proper list"));
            };
            *next = cdr;
            match &mut self.target {
                Target::Vector(elements) => elements.push(car.clone()),
                Target::Reverse(tail) => {
                    *tail = vm
                        .heap
                        .alloc(Object::Pair(car.clone(), tail.clone(), true))?;
                }
            }
        }
        if *next != Value::Nil {
            return Ok(None);
        }
        match &mut self.target {
            Target::Vector(elements) => vm.heap.alloc_vector(elements, true).map(Some),
            Target::Reverse(tail) => Ok(Some(tail.clone())),
        }
    }
}

#[cfg(test)]
mod list_restart_tests {
    use super::*;
    use crate::ErrorKind;
    use triomphe::Arc;
    #[test]
    fn managed_vector_list_rejection_keeps_completed_output_for_retirement() {
        let mut vm = Vm::default();
        let marker = Arc::<str>::from("retained-list-copy");
        let mut work = ListCopy {
            spine: ListSpine::new(Value::Nil),
            cursor: Some(Value::Nil),
            restarting: false,
            target: Target::Vector(alloc::vec![Value::Symbol(marker.clone().into()); 4096]),
        };
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        budget.allocate(1).unwrap();
        vm.attach_budget(Some(budget));
        for _ in 0..2 {
            assert_eq!(work.advance(&mut vm).unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(
                Arc::strong_count(&marker),
                4097,
                "heap rejection dropped list output"
            );
        }
        loop {
            let before = Arc::strong_count(&marker);
            let done = work.retire_step();
            assert!(before - Arc::strong_count(&marker) <= 64);
            if done {
                break;
            }
        }
        assert_eq!(Arc::strong_count(&marker), 1);
        vm.attach_budget(None);
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
    #[test]
    fn restart_retains_wide_payload_and_drains_bounded_pages_after_cancellation_retry() {
        for width in [65, 4096] {
            let mut vm = Vm::default();
            let symbol = Arc::<str>::from("restart-owned-value");
            let value = || Value::Symbol(symbol.clone().into());
            let mut work = ListCopy {
                spine: ListSpine::new(Value::Nil),
                cursor: Some(Value::Nil),
                restarting: false,
                target: Target::Vector(alloc::vec![value(); width]),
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
