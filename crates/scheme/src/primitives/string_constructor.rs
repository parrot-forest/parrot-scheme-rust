use super::{Action, Bundle, character, sequence_buffer};
use crate::{
    Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
};
use alloc::vec::{IntoIter, Vec};

pub(crate) struct StringConstructor {
    pub(crate) remaining: IntoIter<Value>,
    result: Vec<char>,
}

impl StringConstructor {
    const BLOCK: usize = 256;

    pub(super) fn start(vm: &mut Vm, args: &mut Bundle) -> Result<Action> {
        let result = sequence_buffer(vm, args.len())?;
        let mut work = Self {
            remaining: core::mem::take(args).into_iter(),
            result,
        };
        if work.remaining.len() > Self::BLOCK && vm.is_running() {
            return Ok(Action::Work(PendingWork::StringConstructor(work)));
        }
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        if !self.remaining.as_slice().is_empty() {
            vm.charge_work(0)?;
            for value in self.remaining.by_ref().take(Self::BLOCK) {
                self.result.push(character(&value)?);
            }
        }
        if self.remaining.len() == 0 {
            let chars = core::mem::take(&mut self.result);
            vm.heap.alloc(Object::String(chars, true)).map(Some)
        } else {
            Ok(None)
        }
    }
}
