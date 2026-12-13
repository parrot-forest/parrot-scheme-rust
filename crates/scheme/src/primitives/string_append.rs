use super::{Action, Bundle, err, sequence_buffer, string};
use crate::{
    ErrorKind, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
};
use alloc::vec::Vec;

pub(crate) struct StringAppend {
    pub(crate) inputs: Bundle,
    input: usize,
    offset: usize,
    scalar_count: usize,
    // Allocate the destination only after every argument passed validation.
    output: Option<Vec<char>>,
}

impl StringAppend {
    const BLOCK: usize = 256;

    pub(super) fn start(vm: &mut Vm, inputs: Bundle) -> Result<Action> {
        let work = Self {
            inputs,
            input: 0,
            offset: 0,
            scalar_count: 0,
            output: None,
        };
        vm.start_native_work(PendingWork::StringAppend(work), true)
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let mut remaining = Self::BLOCK;
        loop {
            if self.input == self.inputs.len() {
                if let Some(output) = self.output.take() {
                    return vm.heap.alloc(Object::String(output, true)).map(Some);
                }
                self.output = Some(sequence_buffer(vm, self.scalar_count)?);
                self.input = 0;
                continue;
            }
            if remaining == 0 {
                return Ok(None);
            }
            let chars = string(vm, &self.inputs[self.input])?;
            let count = (chars.len() - self.offset).min(Self::BLOCK);
            // Preserve per-input charging and the original 256-scalar block boundaries.
            let cost = count.max(1);
            if cost > remaining {
                return Ok(None);
            }
            if self.offset == 0 {
                vm.charge_work(1)?;
                if self.output.is_none()
                    && chars.len() > crate::unicode::SCALAR_LIMIT - self.scalar_count
                {
                    return Err(err(ErrorKind::Restriction, "String size limit exceeded"));
                }
            }
            let block = &chars[self.offset..self.offset + count];
            if let Some(output) = &mut self.output {
                if count != 0 {
                    vm.charge_work(0)?;
                    output.extend_from_slice(block);
                }
            } else if count != 0 {
                vm.charge_work(count as u64)?;
            }
            self.offset += count;
            remaining -= cost;
            if self.offset == chars.len() {
                if self.output.is_none() {
                    self.scalar_count += chars.len();
                    if self.scalar_count > vm.limits.heap_bytes / 4 {
                        return Err(err(ErrorKind::Resource, "String size limit exceeded"));
                    }
                }
                self.input += 1;
                self.offset = 0;
            }
        }
    }
}
