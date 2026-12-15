//! Fault injection through the production post-update admission and retirement.
use super::{Continuation, Dynamic, DynamicKind, Frame, Vm, dynamic_successor::Successor};
use crate::{ErrorKind, Result, gc_work::TraceSink, heap::Value};
use alloc::{vec, vec::Vec};
use triomphe::Arc;

pub struct DynamicSuccessorProbe {
    vm: Vm,
    marker: Arc<str>,
}
impl DynamicSuccessorProbe {
    pub fn new(transfer: bool, reject_frame: bool) -> Result<Self> {
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.start("42")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        vm.control.frames = Vec::new();
        vm.control.dynamic = Vec::new();
        let marker = Arc::<str>::from("dynamic-successor-refusal");
        let values = || vec![Value::Symbol(marker.clone().into()); 4096];
        let mut entering = Dynamic {
            id: 0,
            kind: DynamicKind::Handler(Value::Symbol(marker.clone().into())),
        };
        for _ in 0..128 {
            entering = Dynamic {
                id: 1,
                kind: DynamicKind::Wind {
                    before: Value::Boolean(false),
                    after: Value::Boolean(false),
                    handlers: vec![entering],
                },
            };
        }
        let next = if transfer {
            Successor::transfer(
                Continuation {
                    frames: vec![Frame::Preserve(values())],
                    dynamic: Vec::new(),
                    activation: 0,
                },
                values(),
                Some(entering),
                Value::Primitive("values"),
            )
        } else {
            Successor::preserve(values(), Value::Primitive("values"))
        };
        vm.set_handlers_then(
            (0..4096)
                .map(|id| Dynamic {
                    id,
                    kind: DynamicKind::Handler(Value::Boolean(false)),
                })
                .collect(),
            next,
        );
        if reject_frame {
            vm.limits.frames = 0;
        }
        Ok(Self { vm, marker })
    }
    pub fn perform(&mut self) -> Result<()> {
        while self.vm.control.dynamic_update.is_some() {
            self.vm.advance_dynamic_update()?;
        }
        Ok(())
    }
    pub fn retire(&mut self) {
        self.vm.clear_frames();
        self.vm.retire_reset_control_values();
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn trace(&mut self) -> Result<()> {
        struct Sink;
        impl<T: Clone> TraceSink<T> for Sink {
            fn push(&mut self, _: T) {}
        }
        let result = (|| {
            self.vm.control.begin()?;
            while !self.vm.control.advance(&mut Sink, &mut Sink, None)? {}
            Ok(())
        })();
        self.vm.control.discard();
        result
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.drain_execution_retirement(None)?;
        self.vm.limits = crate::Limits::default();
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(self.vm.eval("(+ 20 22)")?.values, ["42"]);
        assert_eq!(self.references(), 1);
        Ok(())
    }
}
