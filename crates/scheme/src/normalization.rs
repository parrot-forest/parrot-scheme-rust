use super::{SCALAR_LIMIT, assertion, combining, compose, full, mapped_length};
use crate::{
    Error, ErrorKind, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
    primitives::Action,
};
use alloc::vec::Vec;

// One unit visits one scalar, moves it past one neighbour, or changes phase.
const BLOCK: usize = 256;

enum Phase {
    Measure {
        length: usize,
    },
    Decompose,
    Order {
        cursor: usize,
    },
    Compose {
        output: Vec<char>,
        starter: Option<usize>,
        previous: u32,
    },
}

pub(crate) struct Normalization {
    pub(crate) input: Value,
    compatibility: bool,
    compose_result: bool,
    phase: Phase,
    at: usize,
    swaps_left: usize,
    buffer: Vec<char>,
}

impl Normalization {
    pub(super) fn start(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
        let [input] = args else {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Unicode argument count mismatch",
            ));
        };
        let Object::String(chars, _) = vm.heap.get(input)? else {
            return Err(assertion("Expected string"));
        };
        vm.charge_work(chars.len() as u64)?;
        let mut work = Self {
            input: input.clone(),
            compatibility: name.ends_with("nfkc") || name.ends_with("nfkd"),
            compose_result: name.ends_with('c'),
            phase: Phase::Measure { length: 0 },
            at: 0,
            swaps_left: vm.limits.stack_values,
            buffer: Vec::new(),
        };
        loop {
            if let Some(result) = work.advance(vm)? {
                return Action::return_values([result]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::Normalization(work)));
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match (self.compatibility, self.compose_result) {
            (false, false) => "string-normalize-nfd",
            (false, true) => "string-normalize-nfc",
            (true, false) => "string-normalize-nfkd",
            (true, true) => "string-normalize-nfkc",
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let Object::String(input, _) = vm.heap.get(&self.input)? else {
            return Err(assertion("Expected string"));
        };
        let mapping = if self.compatibility { 5 } else { 4 };
        vm.charge_work(0)?;
        for _ in 0..BLOCK {
            match &mut self.phase {
                Phase::Measure { length } => {
                    if let Some(&c) = input.get(self.at) {
                        *length += mapped_length(c, mapping);
                        if *length > SCALAR_LIMIT {
                            return Err(size_limit());
                        }
                        self.at += 1;
                    } else {
                        // The intrinsic expansion limit precedes the workspace budget.
                        crate::runtime_costs::unicode(vm, input.len(), true, || Ok(()))?;
                        self.buffer
                            .try_reserve_exact(*length)
                            .map_err(|_| allocation_error())?;
                        self.at = 0;
                        self.phase = Phase::Decompose;
                    }
                }
                Phase::Decompose => {
                    if let Some(&c) = input.get(self.at) {
                        let n = mapped_length(c, mapping);
                        if n > SCALAR_LIMIT - self.buffer.len() {
                            return Err(size_limit());
                        }
                        self.buffer.try_reserve(n).map_err(|_| allocation_error())?;
                        full(c, mapping, &mut self.buffer);
                        self.at += 1;
                    } else {
                        self.at = 1;
                        self.phase = Phase::Order { cursor: 1 };
                    }
                }
                Phase::Order { cursor } => {
                    if self.at >= self.buffer.len() {
                        if !self.compose_result {
                            return self.finish(vm);
                        }
                        self.at = 0;
                        self.phase = Phase::Compose {
                            output: Vec::new(),
                            starter: None,
                            previous: 0,
                        };
                        continue;
                    }
                    let class = combining(self.buffer[*cursor]);
                    if class != 0 && *cursor > 0 && combining(self.buffer[*cursor - 1]) > class {
                        self.swaps_left = self.swaps_left.checked_sub(1).ok_or_else(|| {
                            Error::try_message(
                                ErrorKind::Resource,
                                "Unicode normalization work limit exceeded",
                            )
                        })?;
                        self.buffer.swap(*cursor, *cursor - 1);
                        *cursor -= 1;
                    } else {
                        self.at += 1;
                        *cursor = self.at;
                    }
                }
                Phase::Compose {
                    output,
                    starter,
                    previous,
                } => {
                    let Some(&c) = self.buffer.get(self.at) else {
                        let result = core::mem::take(output);
                        return vm.heap.alloc(Object::String(result, true)).map(Some);
                    };
                    self.at += 1;
                    let class = combining(c);
                    if let Some(i) = *starter {
                        if *previous == 0 || *previous < class {
                            if let Some(composite) = compose(output[i], c) {
                                output[i] = composite;
                                continue;
                            }
                        }
                    }
                    if class == 0 {
                        *starter = Some(output.len());
                    }
                    *previous = class;
                    output.try_reserve(1).map_err(|_| allocation_error())?;
                    output.push(c);
                }
            }
        }
        Ok(None)
    }

    fn finish(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        vm.heap
            .alloc(Object::String(core::mem::take(&mut self.buffer), true))
            .map(Some)
    }
}

fn size_limit() -> Error {
    Error::try_message(ErrorKind::Restriction, "Unicode result size limit exceeded")
}

fn allocation_error() -> Error {
    Error::allocation_failed("Unicode normalization allocation failed")
}
