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
    restarting: bool,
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
            restarting: false,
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
        self.restarting = self.prefix_cursor.is_none() && self.args.len() > self.prefix_len;
        self.spine.restart_after_cdr_write();
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<(Value, Bundle)>> {
        if self.restarting {
            vm.charge_work(0)?;
            // The fixed arguments have already been rotated into order. Only
            // the gathered list suffix is invalidated by a host list write.
            let keep = self.args.len().saturating_sub(CHUNK).max(self.prefix_len);
            self.args.truncate(keep);
            self.restarting = self.args.len() > self.prefix_len;
            return Ok(None);
        }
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
            let mut work = ListApply {
                procedure: Value::Primitive("list"),
                args: alloc::vec![value(); width+2],
                prefix_len: 2,
                prefix_cursor: None,
                restarting: false,
                spine: ListSpine::new(Value::Nil),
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
            assert_eq!(work.advance(&vm).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(Arc::strong_count(&symbol), before);
            vm.cancellation = crate::Cancellation::default();
            let mut rounds = 0;
            while Arc::strong_count(&symbol) > 3 {
                let count = Arc::strong_count(&symbol);
                assert!(work.advance(&vm).unwrap().is_none());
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
