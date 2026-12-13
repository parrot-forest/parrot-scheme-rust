use super::{Action, Bundle, ErrorKind, Number, Result, Value, Vm, arity, err, relation};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{gc_work::TraceSink, native_work::PendingWork, runtime_costs};

const VALIDATION_BLOCK: usize = 16;
const CHUNK: usize = 64;

enum Phase {
    Validate(usize),
    Compare(usize),
}

pub(crate) struct NumericComparison {
    name: &'static str,
    args: Bundle,
    phase: Phase,
}

pub(super) fn start(vm: &Vm, name: &'static str, args: Bundle) -> Result<Action> {
    arity(&args, 2, usize::MAX)?;
    let mut work = NumericComparison {
        name,
        args,
        phase: Phase::Validate(0),
    };
    if work.args.len() > CHUNK && vm.is_running() {
        return Ok(Action::Work(PendingWork::NumericComparison(work)));
    }
    loop {
        if let Some(value) = work.advance(vm)? {
            return Action::return_values([value]);
        }
    }
}

impl NumericComparison {
    pub(crate) fn retire_step(&mut self) -> bool {
        crate::native_work::retire_vector(&mut self.args)
    }

    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        page.slice(&self.args);
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        out: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        scan.copy(out, &self.args)
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        match self.phase {
            Phase::Validate(start) => {
                let end = start.saturating_add(CHUNK).min(self.args.len());
                for block in self.args[start..end].chunks(VALIDATION_BLOCK) {
                    vm.charge_work((block.len() / VALIDATION_BLOCK) as u64)?;
                    for value in block {
                        let number = vm.number_optional(value);
                        if self.name == "=" {
                            if number.is_none() {
                                return Err(err(ErrorKind::Assertion, "Expected number"));
                            }
                        } else if number.is_none_or(|n| matches!(n, Number::Complex(_))) {
                            return Err(err(ErrorKind::Type, "Expected real number"));
                        }
                    }
                }
                // Validate every argument before short-circuiting a false pair.
                self.phase = if end == self.args.len() {
                    Phase::Compare(0)
                } else {
                    Phase::Validate(end)
                };
            }
            Phase::Compare(start) => {
                let end = start.saturating_add(CHUNK).min(self.args.len() - 1);
                for pair in self.args[start..=end].windows(2) {
                    let left = vm.number_ref(&pair[0])?;
                    let right = vm.number_ref(&pair[1])?;
                    let yes = if self.name == "=" {
                        runtime_costs::numeric_equal(vm, left, right)?
                    } else {
                        relation(self.name, runtime_costs::compare(vm, left, right)?)
                    };
                    if !yes {
                        return Ok(Some(Value::Boolean(false)));
                    }
                }
                if end == self.args.len() - 1 {
                    return Ok(Some(Value::Boolean(true)));
                }
                self.phase = Phase::Compare(end);
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, ErrorKind};

    #[test]
    fn numeric_comparison_roots_stop_at_cancellation_boundary() {
        struct CancelOnFirst {
            token: Cancellation,
            copied: usize,
        }
        impl TraceSink<Value> for CancelOnFirst {
            fn push(&mut self, _: Value) {
                self.copied += 1;
                if self.copied == 1 {
                    self.token.cancel();
                }
            }
        }
        let token = Cancellation::default();
        let work = PendingWork::NumericComparison(NumericComparison {
            name: "=",
            args: alloc::vec![Value::Nil; 8192],
            phase: Phase::Validate(0),
        });
        let mut sink = CancelOnFirst {
            token: token.clone(),
            copied: 0,
        };
        let error = work
            .roots(&mut sink, &mut RootScan::new(Some(&token)))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(sink.copied, 64);
    }
}
