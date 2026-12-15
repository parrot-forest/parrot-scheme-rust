use super::{
    ConstructionStorage, Error, ErrorKind, Object, Result, Table, Value, Vec, Vm, check,
    publish_table, table_ref,
};

enum Output {
    Copy {
        entries: Vec<(Value, Value, Value)>,
        mutable: bool,
    },
    Columns {
        keys: Vec<Value>,
        values: Option<Vec<Value>>,
    },
}

pub(crate) struct Snapshot {
    pub(crate) input: Value,
    version: u64,
    output: Output,
}

impl Snapshot {
    pub(super) fn new(vm: &Vm, name: &str, args: &[Value]) -> Result<Self> {
        let copy = name == "hashtable-copy";
        if args.len() != 1 && !(copy && args.len() == 2) {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Hashtable argument count mismatch",
            ));
        }
        let source = table_ref(vm, &args[0])?;
        source.charge_snapshot(vm)?;
        let output = if copy {
            let mut entries = Vec::new();
            entries
                .try_reserve_exact(source.entries.len())
                .map_err(|_| {
                    Error::allocation_failed("Hashtable copy workspace allocation failed")
                })?;
            Output::Copy {
                entries,
                mutable: args.get(1).is_some_and(Value::truth),
            }
        } else {
            let column = || {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(source.entries.len())
                    .map_err(|_| {
                        Error::allocation_failed("Hashtable enumeration buffer allocation failed")
                    })?;
                Ok::<_, Error>(values)
            };
            Output::Columns {
                keys: column()?,
                values: (name == "%table-entries").then(column).transpose()?,
            }
        };
        Ok(Self {
            input: args[0].clone(),
            version: source.version,
            output,
        })
    }

    pub(crate) fn name(&self) -> &'static str {
        match &self.output {
            Output::Copy { .. } => "hashtable-copy",
            Output::Columns { values: None, .. } => "hashtable-keys",
            Output::Columns {
                values: Some(_), ..
            } => "%table-entries",
        }
    }

    // Until publication all copied handles remain reachable through input.
    // The VM cannot run Scheme callbacks between chunks of this operation.
    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let source = table_ref(vm, &self.input)?;
        check(source, self.version)?;
        let start = match &self.output {
            Output::Copy { entries, .. } => entries.len(),
            Output::Columns { keys, .. } => keys.len(),
        };
        let end = (start + 32).min(source.entries.len());
        for entry in &source.entries[start..end] {
            vm.charge_work(0)?;
            match &mut self.output {
                Output::Copy { entries, .. } => entries.push(entry.clone()),
                Output::Columns { keys, values } => {
                    keys.push(entry.1.clone());
                    if let Some(values) = values {
                        values.push(entry.2.clone());
                    }
                }
            }
        }
        if end < source.entries.len() {
            return Ok(None);
        }
        let result = match &mut self.output {
            Output::Copy { entries, mutable } => {
                let table = Table {
                    hash: source.hash.clone(),
                    equivalence: source.equivalence.clone(),
                    mutable: *mutable,
                    version: 0,
                    entries: core::mem::take(entries),
                };
                publish_table(vm, table, None)?
            }
            Output::Columns { keys, values } => {
                let keys = vm.heap.alloc_vector(keys, true)?;
                let Some(values) = values else {
                    return Ok(Some(keys));
                };
                let values = vm.heap.alloc_vector(values, true)?;
                let pair = crate::vm::return_bundle([keys, values])?;
                vm.heap.alloc(Object::Vector(pair.into(), true))?
            }
        };
        Ok(Some(result))
    }

    pub(crate) fn retire_step(&mut self) -> bool {
        match &mut self.output {
            Output::Copy { entries, .. } => entries.pop().is_none(),
            Output::Columns { keys, values } => {
                keys.pop().is_none() && values.as_mut().and_then(Vec::pop).is_none()
            }
        }
    }

    pub(super) fn finish(mut self, vm: &mut Vm) -> Result<Value> {
        loop {
            match self.advance(vm) {
                Ok(Some(result)) => return Ok(result),
                Ok(None) => continue,
                Err(error) => {
                    vm.retire_construction(match self.output {
                        Output::Copy { entries, .. } => ConstructionStorage::Entries(entries),
                        Output::Columns { keys, values } => {
                            ConstructionStorage::Columns(keys, values.unwrap_or_default())
                        }
                    });
                    return Err(error);
                }
            }
        }
    }
}
