//! Direct production-path probe for deterministic allocator fault injection.
use super::{Bundle, Continuation, Dynamic, DynamicKind, Frame, Vm};
use crate::{Error, ErrorKind, Result, heap::Value};
use alloc::{boxed::Box, vec, vec::Vec};
use triomphe::Arc;

pub struct ReturnLocalsProbe {
    vm: Vm,
    input: Option<Bundle>,
    target: Option<Continuation>,
    marker: Arc<str>,
}
impl ReturnLocalsProbe {
    pub fn new(kind: u8) -> Result<Self> {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.start("42")?;
        vm.drain_execution_retirement(None)?;
        let marker = Arc::<str>::from("return-locals-refusal");
        let values = || vec![Value::Symbol(marker.clone().into()); 4096];
        let wind = || Dynamic {
            id: 10,
            kind: DynamicKind::Wind {
                before: Value::Primitive("values"),
                after: Value::Primitive("values"),
                handlers: (0..4096)
                    .map(|id| Dynamic {
                        id,
                        kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
                    })
                    .collect(),
            },
        };
        let target = || Continuation {
            frames: vec![Frame::Preserve(values())],
            dynamic: Vec::new(),
            activation: 0,
        };
        let mut saved = None;
        match kind {
            0 | 4 => {
                vm.control.frames = vec![Frame::WindEnter(
                    wind(),
                    if kind == 0 {
                        Value::Boolean(false)
                    } else {
                        Value::Primitive("values")
                    },
                )]
            }
            1 => {
                vm.control.frames = vec![Frame::Raised {
                    dynamic: vec![wind()],
                    continuable: false,
                }];
                let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                    allocation_bytes: 1,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                    ..Default::default()
                })?;
                budget.allocate(1)?;
                vm.attach_budget(Some(budget));
            }
            2 => {
                vm.control.frames = vec![Frame::Transfer {
                    target: Box::new(target()),
                    values: values(),
                    entering: Some(wind()),
                }]
            }
            3 => {
                vm.control.dynamic = vec![wind()];
                saved = Some(target());
            }
            _ => return Err(Error::try_message(ErrorKind::Range, "Unknown return probe")),
        }
        Ok(Self {
            vm,
            input: Some(values()),
            target: saved,
            marker,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        let values = self.input.take().expect("one return probe operation");
        if let Some(target) = self.target.take() {
            self.vm.transfer(target, values)?;
        } else {
            self.vm.deliver(values)?;
        }
        // Keep the original probe's allocation scope through the now-deferred
        // dynamic update, target boxing and successor frame admission.
        while self.vm.control.dynamic_update.is_some() {
            self.vm.advance_dynamic_update()?;
        }
        Ok(())
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.drain_execution_retirement(None)?;
        self.vm.attach_budget(None);
        self.vm.clear_frames();
        self.vm.retire_reset_control_values();
        self.vm.drain_execution_retirement(None)?;
        self.vm.cancel();
        assert_eq!(
            self.vm.run_slice(1).err().unwrap().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(self.vm.eval("(+ 20 22)")?.values, ["42"]);
        assert_eq!(self.references(), 1);
        Ok(())
    }
}
