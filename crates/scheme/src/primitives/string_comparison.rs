use super::{Action, Bundle, Result, Value, Vm, arity, relation, string};
use crate::native_work::PendingWork;
use crate::{Error, ErrorKind, unicode};
use core::cmp::Ordering;

enum Phase {
    Validate(usize),
    Compare { pair: usize },
}

#[derive(Default)]
struct Cursor {
    offset: usize,
    // The unconsumed expansion points into the immutable Unicode table.
    expansion: &'static str,
}

impl Cursor {
    fn next(&mut self, input: &[char], folded: bool) -> Option<char> {
        if self.expansion.is_empty() {
            let c = *input.get(self.offset)?;
            self.offset += 1;
            if !folded {
                return Some(c);
            }
            match unicode::fold_mapping(c) {
                None => return Some(c),
                Some(mapping) => self.expansion = mapping,
            }
        }
        let c = self
            .expansion
            .chars()
            .next()
            .expect("nonempty case fold mapping");
        self.expansion = &self.expansion[c.len_utf8()..];
        Some(c)
    }
}

pub(crate) struct StringComparison {
    pub(crate) name: &'static str,
    pub(crate) args: Bundle,
    phase: Phase,
    matches: bool,
    folded: bool,
    left: Cursor,
    right: Cursor,
}

pub(crate) fn start(vm: &mut Vm, name: &'static str, args: Bundle) -> Result<Action> {
    let folded = name.starts_with("string-ci");
    if folded && args.len() < 2 {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Unicode argument count mismatch",
        ));
    }
    arity(&args, 2, usize::MAX)?;
    let work = StringComparison {
        name,
        args,
        phase: Phase::Validate(0),
        matches: true,
        folded,
        left: Cursor::default(),
        right: Cursor::default(),
    };
    vm.start_native_work(PendingWork::StringComparison(work), true)
}

impl StringComparison {
    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        // Empty strings still consume a scheduling step when a pair finishes.
        for _ in 0..64 {
            match &mut self.phase {
                Phase::Validate(next) => {
                    if self.folded {
                        unicode::admit_folded_comparison(vm, &self.args[*next])?;
                    } else {
                        string(vm, &self.args[*next])?;
                        vm.charge_work(1)?;
                    }
                    *next += 1;
                    if *next == self.args.len() {
                        self.phase = Phase::Compare { pair: 0 };
                    }
                }
                Phase::Compare { pair } => {
                    let left = string(vm, &self.args[*pair])?;
                    let right = string(vm, &self.args[*pair + 1])?;
                    let a = self.left.next(left, self.folded);
                    let b = self.right.next(right, self.folded);
                    let order = a.cmp(&b);
                    if a.is_some() && b.is_some() {
                        if !self.folded {
                            vm.charge_work(1)?;
                        }
                        if order == Ordering::Equal {
                            continue;
                        }
                    }
                    self.matches &= relation(self.name, Some(order));
                    *pair += 1;
                    if *pair == self.args.len() - 1 {
                        return Ok(Some(Value::Boolean(self.matches)));
                    }
                    self.left = Cursor::default();
                    self.right = Cursor::default();
                }
            }
        }
        Ok(None)
    }
}
