use super::*;

/// Values detached during construction. Each maintenance step releases at most 64 leaves.
pub(crate) enum ConstructionStorage {
    Columns(Vec<Value>, Vec<Value>),
    SyntaxFrames(Vec<Bundle>),
    Entries(Vec<(Value, Value, Value)>),
    Bindings(EnvBindings, Vec<Bundle>),
}
impl ConstructionStorage {
    pub(crate) fn needs_retirement(&self) -> bool {
        match self {
            Self::Columns(a, b) => a.len() + b.len() > 4,
            Self::Entries(entries) => entries.len() > 1,
            Self::SyntaxFrames(frames) => !frames.is_empty(),
            Self::Bindings(bindings, groups) => {
                bindings.len() > 4 || groups.len() > 4 || groups.iter().any(|v| v.len() > 1)
            }
        }
    }
    pub(crate) fn advance(&mut self) -> bool {
        match self {
            Self::SyntaxFrames(frames) => {
                release_bundles(frames);
                frames.is_empty()
            }
            Self::Columns(a, b) => {
                let take = a.len().min(64);
                a.truncate(a.len() - take);
                b.truncate(b.len().saturating_sub(64 - take));
                a.is_empty() && b.is_empty()
            }
            Self::Bindings(bindings, groups) => {
                if !bindings.is_empty() {
                    for _ in 0..64 {
                        if bindings.pop_first().is_none() {
                            break;
                        }
                    }
                } else {
                    release_bundles(groups);
                }
                bindings.is_empty() && groups.is_empty()
            }
            Self::Entries(entries) => {
                entries.truncate(entries.len().saturating_sub(21));
                entries.is_empty()
            }
        }
    }
}

/// Empty groups also consume a step, so a stack of zero-value returns stays bounded.
pub(super) fn release_bundles(groups: &mut Vec<Bundle>) {
    let mut left = 64;
    while left > 0 {
        let Some(group) = groups.last_mut() else {
            break;
        };
        let items = left.min(group.len());
        group.truncate(group.len() - items);
        left -= items;
        if group.is_empty() {
            groups.pop();
            left = left.saturating_sub(1);
        }
    }
}

impl Vm {
    pub(super) fn case_closure(&mut self, count: usize) -> Result<Value> {
        let mut clauses = self.operand_workspace(count)?;
        let mut operand = Vec::new();
        let result = (|| {
            for _ in 0..count {
                operand = self.pop_bundle()?;
                let value = Self::single_operand(&mut operand)?;
                clauses.push(value);
                self.recycle_operand(core::mem::take(&mut operand));
            }
            clauses.reverse();
            let mut object = Object::CaseClosure(core::mem::take(&mut clauses));
            let value = self.heap.alloc_retained(&mut object);
            if let Object::CaseClosure(retained) = object {
                clauses = retained;
            }
            value
        })();
        self.retire_construction(ConstructionStorage::Columns(clauses, operand));
        result
    }

    fn publish_environment(&mut self, parent: Value, bindings: &mut EnvBindings) -> Result<Value> {
        let mut object = Object::Env {
            parent: Some(parent),
            bindings: core::mem::take(bindings),
        };
        let result = self.heap.alloc_retained(&mut object);
        if let Object::Env {
            bindings: rejected, ..
        } = object
        {
            *bindings = rejected;
        }
        result
    }

    pub(super) fn call_environment(
        &mut self,
        function: usize,
        parent: Value,
        args: &[Value],
    ) -> Result<Value> {
        let f = self.function(function);
        if args.len() < f.params.len() || (f.rest.is_none() && args.len() != f.params.len()) {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Procedure argument count mismatch",
            ));
        }
        if let Some(names) = f.param_slots.clone() {
            let required = f.params.len();
            let has_rest = f.rest.is_some();
            let slot_count = names.len();
            self.check_allocation(slot_count, core::mem::size_of::<Option<Value>>())?;
            let mut slots = Vec::new();
            slots
                .try_reserve_exact(slot_count)
                .map_err(|_| Error::allocation_failed("Lexical frame allocation failed"))?;
            for value in &args[..required] {
                slots.push(Some(value.clone()));
            }
            if has_rest {
                let value = self.list(&args[required..], Value::Nil, true)?;
                slots.push(Some(value));
            }
            return self.heap.alloc(Object::LexicalEnv {
                parent,
                slots,
                names,
            });
        }
        self.heap
            .check_environment(f.params.iter().chain(&f.rest), |work| {
                self.charge_work(work)
            })?;
        let mut bindings = EnvBindings::default();
        let result = (|| {
            let f = self.function(function);
            for (name, value) in f.params.iter().zip(args) {
                bindings.insert_owned(copy_formal(name)?, Some(value.clone()))?;
            }
            let rest = f.rest.as_deref().map(copy_formal).transpose()?;
            let required = f.params.len();
            if let Some(name) = rest {
                let value = self.list(&args[required..], Value::Nil, true)?;
                bindings.insert_owned(name, Some(value))?;
            }
            self.publish_environment(parent, &mut bindings)
        })();
        self.retire_construction(ConstructionStorage::Bindings(bindings, Vec::new()));
        result
    }

    pub(super) fn bind_values_environment(
        &mut self,
        groups: &[(Vec<String>, Option<String>)],
        parent: Value,
    ) -> Result<Value> {
        let mut bundles = self.operand_workspace(groups.len())?;
        self.heap.check_environment(
            groups
                .iter()
                .flat_map(|(fixed, rest)| fixed.iter().chain(rest)),
            |work| self.charge_work(work),
        )?;
        let mut bindings = EnvBindings::default();
        let result = (|| {
            for _ in groups {
                bundles.push(self.pop_bundle()?);
            }
            for ((names, rest), values) in groups.iter().zip(bundles.iter().rev()) {
                if values.len() < names.len() || (rest.is_none() && values.len() != names.len()) {
                    return Err(Error::try_message(
                        ErrorKind::Arity,
                        "Values binding count mismatch",
                    ));
                }
                for (name, value) in names.iter().zip(values) {
                    bindings.insert_owned(copy_formal(name)?, Some(value.clone()))?;
                }
                if let Some(name) = rest {
                    let value = self.list(&values[names.len()..], Value::Nil, true)?;
                    bindings.insert_owned(copy_formal(name)?, Some(value))?;
                }
            }
            self.publish_environment(parent, &mut bindings)
        })();
        self.retire_construction(ConstructionStorage::Bindings(bindings, bundles));
        result
    }
}

/// Import can be called again by a paused host before a maintenance slice.
/// Pay down old failed groups as new groups and leaves are admitted.
#[derive(Default)]
pub(super) struct ImportWorkspace {
    pub(super) active: Vec<Bundle>,
    discarded: Vec<Bundle>,
}
impl ImportWorkspace {
    pub(super) fn new(stored: Vec<Bundle>) -> Self {
        if stored.is_empty() {
            Self {
                active: stored,
                discarded: Vec::new(),
            }
        } else {
            Self {
                active: Vec::new(),
                discarded: stored,
            }
        }
    }
    fn release_one(&mut self) {
        if let Some(last) = self.discarded.last_mut() {
            if last.pop().is_none() {
                self.discarded.pop();
            }
        }
    }
    pub(super) fn open(&mut self, buffer: Bundle) -> Result<()> {
        self.release_one();
        self.active
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Datum import stack allocation failed"))?;
        if !self.discarded.is_empty() {
            self.discarded
                .try_reserve(self.active.len() + 1)
                .map_err(|_| {
                    Error::allocation_failed("Datum import retirement allocation failed")
                })?;
        }
        self.active.push(buffer);
        Ok(())
    }
    pub(super) fn push(&mut self, index: usize, value: Value) {
        self.release_one();
        self.active[index].push(value);
    }
    pub(super) fn finish(mut self) -> Vec<Bundle> {
        if self.discarded.is_empty() {
            self.active
        } else {
            // open reserved for every active ancestor, including the failing group.
            self.discarded.append(&mut self.active);
            self.discarded
        }
    }
}
