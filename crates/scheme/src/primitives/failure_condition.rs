use super::{Action, string};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{
    Error, Result, Vm, gc_work::TraceSink, heap::Value, native_work::PendingWork, vm::Bundle,
};
use alloc::vec::Vec;

pub(crate) struct FailureCondition {
    args: Bundle,
    pub(crate) name: &'static str,
    message: Vec<char>,
    irritants: Value,
}

impl FailureCondition {
    pub(crate) fn retire_step(&mut self) -> bool {
        crate::native_work::retire_vector(&mut self.args)
    }

    const CHARS: usize = 256;
    const PAIRS: usize = 32;

    pub(crate) fn start(vm: &mut Vm, name: &str, args: &mut Bundle) -> Result<Action> {
        let length = string(vm, &args[1])?.len();
        let mut message = Vec::new();
        message
            .try_reserve_exact(length)
            .map_err(|_| Error::allocation_failed("Condition message allocation failed"))?;
        let wide = length > Self::CHARS || args.len() - 2 > Self::PAIRS;
        let mut work = Self {
            args: core::mem::take(args),
            name: if name == "error" {
                "error"
            } else {
                "assertion-violation"
            },
            message,
            irritants: Value::Nil,
        };
        if wide && vm.is_running() {
            return Ok(Action::Work(PendingWork::Failure(work)));
        }
        loop {
            if let Some(condition) = work.advance(vm)? {
                return Ok(Action::Raise(condition, false));
            }
        }
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        page.push(self.irritants.clone());
        page.slice(&self.args);
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        roots.push(self.irritants.clone());
        scan.copy(roots, &self.args)
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let source = string(vm, &self.args[1])?;
        let offset = self.message.len();
        let count = (source.len() - offset).min(Self::CHARS);
        self.message
            .extend_from_slice(&source[offset..offset + count]);
        if self.message.len() < source.len() {
            return Ok(None);
        }
        let start = self.args.len().saturating_sub(Self::PAIRS).max(2);
        self.irritants = vm.list(&self.args[start..], self.irritants.clone(), false)?;
        self.args.truncate(start);
        if start > 2 {
            return Ok(None);
        }
        let who = (self.args[0] != Value::Boolean(false)).then(|| self.args[0].clone());
        let kind = if self.name == "error" {
            "&error"
        } else {
            "&assertion"
        };
        vm.finish_failure_condition(
            kind,
            core::mem::take(&mut self.message),
            who,
            self.irritants.clone(),
        )
        .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use crate::{ErrorKind, RunState, Vm};
    use alloc::format;

    fn reach(vm: &mut Vm, program: &str, name: &str) {
        vm.start(program).unwrap();
        for _ in 0..20000 {
            if vm
                .native_work
                .as_ref()
                .is_some_and(|work| work.name() == name)
            {
                return;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("missing {name} work");
    }

    #[test]
    fn wide_raises_yield_keep_gc_roots_and_leave_the_handler_unmodified_on_cancel() {
        for name in ["error", "assertion-violation"] {
            let mut vm = Vm::default();
            vm.eval("(define saved 'old) (define arg (vector 1)) (define msg (make-string 769 #\\x3bb))").unwrap();
            let program = format!(
                "(set! saved (guard (c (else c)) (apply {name} 'origin msg (vector->list (make-vector 65 arg)))))"
            );
            for steps in [1, 3, 4, 5] {
                reach(&mut vm, &program, name);
                for _ in 0..steps {
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                    assert!(
                        vm.native_work
                            .as_ref()
                            .is_some_and(|work| work.name() == name)
                    );
                    vm.try_collect_garbage().unwrap();
                }
                vm.cancel();
                assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
                assert_eq!(vm.eval("saved").unwrap().values, ["old"]);
            }
            reach(&mut vm, &program, name);
            while vm
                .native_work
                .as_ref()
                .is_some_and(|work| work.name() == name)
            {
                vm.try_collect_garbage().unwrap();
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            while matches!(vm.run_slice(1).unwrap(), RunState::Yielded) {}
            let check = format!("(let ((args (condition-irritants saved)) (s (condition-message saved)))
                (vector-set! arg 0 42) (string-set! msg 768 #\\x41)
                (list ({name}? saved) (condition-who saved) (length args) (eq? (car args) (list-ref args 64))
                      (vector-ref (car args) 0) (string-length s) (char->integer (string-ref s 768))))");
            assert_eq!(
                vm.eval(&check).unwrap().values,
                ["(#t origin 65 #t 42 769 955)"]
            );
        }
    }

    #[test]
    fn wide_unhandled_raise_preserves_message_and_recovers() {
        for length in [255, 256, 257, 1025] {
            let mut vm = Vm::default();
            let span = vm
                .eval(&format!("(error #f (make-string {length} #\\x1f642))"))
                .unwrap_err();
            assert_eq!(span.kind, ErrorKind::Uncaught);
            assert_eq!(span.message.as_str(), "🙂".repeat(length).as_str());
            assert!(span.condition.is_some());
            assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        }
    }
}
