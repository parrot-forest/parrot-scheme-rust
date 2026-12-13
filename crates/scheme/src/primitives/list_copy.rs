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
        let mut work = Self {
            spine: ListSpine::new(input),
            cursor: None,
            target,
        };
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::ListCopy(work)));
            }
        }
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
            Target::Vector(elements) => *elements = Bundle::new(),
            Target::Reverse(tail) => *tail = Value::Nil,
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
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
            Target::Vector(elements) => vm
                .heap
                .alloc(Object::Vector(core::mem::take(elements), true))
                .map(Some),
            Target::Reverse(tail) => Ok(Some(tail.clone())),
        }
    }
}
