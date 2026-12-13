use super::{
    Action, Value, Vm, eqv, identity, pair, scalar_equality,
    structural_equality::StructuralEquality,
};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::{Error, ErrorKind, Result, gc_work::TraceSink, native_work::PendingWork};
use triomphe::Arc;

enum Compare {
    Symbols(Arc<str>, Arc<str>, usize),
    Objects(StructuralEquality),
}

struct PendingMatch {
    rejected: bool,
    comparison: Compare,
    found: Value,
}

pub(crate) struct ListSearch {
    name: &'static str,
    association: bool,
    key: Value,
    cursor: Value,
    anchor: Value,
    traversed: u64,
    pending: Option<PendingMatch>,
}

impl ListSearch {
    pub(crate) fn retire_step(&mut self) -> bool {
        match &mut self.pending {
            Some(PendingMatch {
                comparison: Compare::Objects(work),
                ..
            }) => work.retire_step(),
            _ => true,
        }
    }

    pub(super) fn start(vm: &Vm, name: &str, key: Value, cursor: Value) -> Result<Action> {
        let name = match name {
            "memq" => "memq",
            "memv" => "memv",
            "member" => "member",
            "assq" => "assq",
            "assv" => "assv",
            "assoc" => "assoc",
            _ => unreachable!("list search procedure"),
        };
        let mut search = Self {
            name,
            association: name.starts_with("ass"),
            key,
            anchor: cursor.clone(),
            cursor,
            traversed: 0,
            pending: None,
        };
        loop {
            if let Some(result) = search.advance(vm)? {
                return Action::return_values([result]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::ListSearch(search)));
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    fn next(&mut self, vm: &Vm) -> Result<()> {
        self.cursor = pair(vm, &self.cursor)?.1;
        if self.cursor == self.anchor {
            return Err(Error::try_message(ErrorKind::Type, "Cyclic search list"));
        }
        self.traversed = self.traversed.saturating_add(1);
        if self.traversed.is_power_of_two() {
            self.anchor = self.cursor.clone();
        }
        Ok(())
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        // The list walk and its nested key comparisons share a single slice.
        let mut remaining = 64;
        while remaining > 0 {
            remaining -= 1;
            if let Some(pending) = &mut self.pending {
                if pending.rejected {
                    if let Compare::Objects(walk) = &mut pending.comparison {
                        if !walk.retire_step() {
                            continue;
                        }
                    }
                    self.pending = None;
                    self.next(vm)?;
                    continue;
                }
                let result = match &mut pending.comparison {
                    Compare::Symbols(a, b, offset) => {
                        scalar_equality::symbol_step(vm, a, b, offset)?
                    }
                    Compare::Objects(walk) => walk
                        .advance_with_budget(vm, &mut remaining)?
                        .map(|v| v.truth()),
                };
                match result {
                    Some(true) => return Ok(Some(pending.found.clone())),
                    None => return Ok(None),
                    Some(false) => {
                        pending.rejected = true;
                        continue;
                    }
                }
            }
            vm.charge_work(1)?;
            if self.cursor == Value::Nil {
                return Ok(Some(Value::Boolean(false)));
            }
            let entry = pair(vm, &self.cursor)?.0;
            let (test, found) = if self.association {
                (pair(vm, &entry)?.0, entry)
            } else {
                (entry, self.cursor.clone())
            };
            let matches = match (&self.key, &test) {
                (Value::Symbol(a), Value::Symbol(b)) => {
                    let mut offset = 0;
                    match scalar_equality::symbol_step(vm, a, b, &mut offset)? {
                        Some(matches) => matches,
                        None => {
                            self.pending = Some(PendingMatch {
                                rejected: false,
                                comparison: Compare::Symbols(a.clone(), b.clone(), offset),
                                found,
                            });
                            continue;
                        }
                    }
                }
                (Value::Object(_), Value::Object(_)) if matches!(self.name, "member" | "assoc") => {
                    let walk = StructuralEquality::new(self.key.clone(), test)?;
                    self.pending = Some(PendingMatch {
                        rejected: false,
                        comparison: Compare::Objects(walk),
                        found,
                    });
                    continue;
                }
                _ if self.name.ends_with('q') => identity(vm, &self.key, &test)?,
                _ => eqv(vm, &self.key, &test)?,
            };
            if matches {
                return Ok(Some(found));
            }
            self.next(vm)?;
        }
        Ok(None)
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        for value in [&self.key, &self.cursor, &self.anchor] {
            page.push(value.clone());
        }
        if let Some(pending) = &self.pending {
            page.push(pending.found.clone());
            if let Compare::Objects(walk) = &pending.comparison {
                walk.root_page(page);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        for v in [&self.key, &self.cursor, &self.anchor] {
            roots.push(v.clone());
        }
        if let Some(pending) = &self.pending {
            roots.push(pending.found.clone());
            if let Compare::Objects(walk) = &pending.comparison {
                walk.roots(roots, scan)?;
            }
        }
        Ok(())
    }
}
