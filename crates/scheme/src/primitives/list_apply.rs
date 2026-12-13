use super::{Action, Bundle};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{
    Result, Vm,
    gc_work::TraceSink,
    heap::Value,
    native_work::PendingWork,
    vm::list_spine::{CHUNK, ListSpine},
};

pub(crate) struct ListApply {
    procedure: Value,
    args: Bundle,
    prefix_len: usize,
    prefix_cursor: Option<usize>,
    spine: ListSpine,
}

impl ListApply {
    pub(crate) fn retire_step(&mut self) -> bool {
        crate::native_work::retire_vector(&mut self.args)
    }

    pub(super) fn start(vm: &Vm, mut args: Bundle) -> Result<Action> {
        let tail = args.pop().expect("checked apply arity");
        let procedure = core::mem::replace(&mut args[0], Value::Unspecified);
        let mut work = Self {
            procedure,
            prefix_len: args.len() - 1,
            prefix_cursor: Some(0),
            args,
            spine: ListSpine::new(tail),
        };
        loop {
            if let Some((proc, args)) = work.advance(vm)? {
                return Ok(Action::Apply(proc, args));
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::ListApply(work)));
            }
        }
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        page.push(self.procedure.clone());
        self.spine.roots(page);
        page.slice(&self.args);
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        roots.push(self.procedure.clone());
        self.spine.roots(roots);
        scan.copy(roots, &self.args)
    }

    pub(crate) fn restart(&mut self) {
        if self.prefix_cursor.is_none() {
            self.args.truncate(self.prefix_len);
        }
        self.spine.restart_after_cdr_write();
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<(Value, Bundle)>> {
        let mut remaining = CHUNK;
        if let Some(start) = self.prefix_cursor {
            // Move the vacant procedure slot to the end without shifting every fixed argument at once.
            let stop = (start + CHUNK).min(self.prefix_len);
            self.args[start..=stop].rotate_left(1);
            if stop < self.prefix_len {
                self.prefix_cursor = Some(stop);
                return Ok(None);
            }
            self.prefix_cursor = None;
            self.args.pop();
            remaining -= stop - start;
        }
        if !self
            .spine
            .append_limited(vm, &mut self.args, &mut remaining)?
        {
            return Ok(None);
        }
        Ok(Some((
            self.procedure.clone(),
            core::mem::take(&mut self.args),
        )))
    }
}
