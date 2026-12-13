use super::{SCALAR_LIMIT, assertion, full, mapped_length, properties, string_length};
use crate::{
    Error, ErrorKind, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
    primitives::Action,
};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Operation {
    Upper = 0,
    Lower = 1,
    Title = 2,
    Fold = 3,
}

// Lookahead cursors advance monotonically, including across a slice boundary.
#[derive(Default)]
struct Context {
    at: usize,
    word_ahead: usize,
    case_ahead: usize,
    previous_word: Option<u32>,
    last_word: Option<u32>,
    odd_regional: bool,
    titled: bool,
    left_cased: bool,
}

fn ignored(class: u32) -> bool {
    matches!(class, 2 | 9 | 21)
}
fn letter(class: u32) -> bool {
    matches!(class, 1 | 14)
}
fn mid_letter(class: u32) -> bool {
    matches!(class, 4 | 11 | 15)
}
fn mid_numeric(class: u32) -> bool {
    matches!(class, 5 | 11 | 15)
}

impl Context {
    fn boundary(&self, input: &[char], props: u32) -> bool {
        if self.at == 0 {
            return true;
        }
        let immediate = properties(input[self.at - 1]) >> 24;
        let b = props >> 24;
        if immediate == 8 && b == 10 {
            return false;
        }
        if matches!(immediate, 8 | 10 | 12) || matches!(b, 8 | 10 | 12) {
            return true;
        }
        if immediate == 21 && props & 64 != 0 || immediate == 22 && b == 22 || ignored(b) {
            return false;
        }
        let Some(a) = self.last_word else {
            return true;
        };
        let previous = self.previous_word;
        let next = input.get(self.word_ahead).map(|c| properties(*c) >> 24);
        if letter(a) && letter(b)
            || a == 6 && b == 6
            || letter(a) && b == 6
            || a == 6 && letter(b)
            || a == 3 && b == 3
        {
            return false;
        }
        if letter(a) && mid_letter(b) && next.is_some_and(letter)
            || mid_letter(a) && letter(b) && previous.is_some_and(letter)
        {
            return false;
        }
        if a == 14 && b == 15
            || a == 14 && b == 16 && next == Some(14)
            || a == 16 && b == 14 && previous == Some(14)
        {
            return false;
        }
        if a == 6 && mid_numeric(b) && next == Some(6)
            || mid_numeric(a) && b == 6 && previous == Some(6)
        {
            return false;
        }
        if matches!(a, 1 | 14 | 6 | 3 | 7) && b == 7 || a == 7 && matches!(b, 1 | 14 | 6 | 3) {
            return false;
        }

        !(a == 13 && b == 13 && self.odd_regional)
    }

    fn record(&mut self, props: u32) {
        let class = props >> 24;
        if !ignored(class) {
            self.odd_regional = class == 13 && !self.odd_regional;
            self.previous_word = self.last_word;
            self.last_word = Some(class);
        }
        if props & 32 == 0 {
            self.left_cased = props & 16 != 0;
        }
        self.at += 1;
    }
}

enum Phase {
    Measure(usize),
    Write(Vec<char>),
}
pub(crate) struct Casing {
    pub(crate) input: Value,
    op: Operation,
    phase: Phase,
    context: Context,
}
impl Casing {
    pub(super) fn start(vm: &mut Vm, op: Operation, args: &[Value]) -> Result<Action> {
        let [input] = args else {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Unicode argument count mismatch",
            ));
        };
        let len = string_length(vm, input)?;
        vm.charge_work(len as u64)?;
        if len > SCALAR_LIMIT {
            return Err(size_limit());
        }
        let mut work = Self {
            input: input.clone(),
            op,
            phase: Phase::Measure(0),
            context: Context::default(),
        };
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::Casing(work)));
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match self.op {
            Operation::Upper => "string-upcase",
            Operation::Lower => "string-downcase",
            Operation::Title => "string-titlecase",
            Operation::Fold => "string-foldcase",
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let Object::String(input, _) = vm.heap.get(&self.input)? else {
            return Err(assertion("Expected string"));
        };
        vm.charge_work(0)?;
        for _ in 0..256 {
            let ctx = &mut self.context;
            let Some(&c) = input.get(ctx.at) else {
                match &mut self.phase {
                    Phase::Measure(length) => {
                        crate::runtime_costs::unicode(vm, input.len(), false, || Ok(()))?;
                        let mut result = Vec::new();
                        result.try_reserve_exact(*length).map_err(|_| {
                            Error::allocation_failed("Unicode case output allocation failed")
                        })?;
                        self.phase = Phase::Write(result);
                        self.context = Context::default();
                        continue;
                    }
                    Phase::Write(result) => {
                        return vm
                            .heap
                            .alloc(Object::String(core::mem::take(result), true))
                            .map(Some);
                    }
                }
            };
            let needs_context = self.op == Operation::Title
                || self.op == Operation::Lower && matches!(self.phase, Phase::Write(_));
            let props = if needs_context { properties(c) } else { 0 };
            if self.op == Operation::Title {
                ctx.word_ahead = ctx.word_ahead.max(ctx.at + 1);
                if input
                    .get(ctx.word_ahead)
                    .is_some_and(|ch| ignored(properties(*ch) >> 24))
                {
                    ctx.word_ahead += 1;
                    continue;
                }
            }
            // A capital sigma followed by case-ignorable scalars needs right context even
            // when the lookahead crosses multiple scheduling slices.
            if matches!(self.op, Operation::Title | Operation::Lower)
                && c == 'Σ'
                && matches!(self.phase, Phase::Write(_))
            {
                ctx.case_ahead = ctx.case_ahead.max(ctx.at + 1);
                if input
                    .get(ctx.case_ahead)
                    .is_some_and(|ch| properties(*ch) & 32 != 0)
                {
                    ctx.case_ahead += 1;
                    continue;
                }
            }
            let op = if self.op == Operation::Title {
                if ctx.boundary(input, props) {
                    ctx.titled = false;
                }
                if ctx.titled {
                    Some(Operation::Lower)
                } else if props & 16 != 0 {
                    ctx.titled = true;
                    Some(Operation::Title)
                } else {
                    None
                }
            } else {
                Some(self.op)
            };
            match &mut self.phase {
                Phase::Measure(length) => {
                    *length += op.map_or(1, |op| mapped_length(c, op as usize));
                    if *length > SCALAR_LIMIT {
                        return Err(size_limit());
                    }
                }
                Phase::Write(out) => match op {
                    Some(Operation::Lower)
                        if c == 'Σ'
                            && ctx.left_cased
                            && input
                                .get(ctx.case_ahead)
                                .is_none_or(|ch| properties(*ch) & 16 == 0) =>
                    {
                        out.push('ς')
                    }
                    Some(op) => full(c, op as usize, out),
                    None => out.push(c),
                },
            }
            if needs_context {
                ctx.record(props);
            } else {
                ctx.at += 1;
            }
        }
        Ok(None)
    }
}
fn size_limit() -> Error {
    Error::try_message(ErrorKind::Restriction, "Unicode result size limit exceeded")
}
