use super::{
    ConstructionStorage, Error, ErrorKind, MAX_ENTRIES, Result, Table, ToPrimitive, Value, Vec, Vm,
    assertion, check, natural, publish_table, table_ref, write,
};
use crate::vm::{Bundle, return_bundle};

const BLOCK: usize = 32;

enum Phase {
    Copy,
    Scan { next: usize, insertion: usize },
    Shift { at: usize, target: usize },
}

// The source table owns the copied references until exchange. The argument
// roots additionally retain any new hash, key and value across VM slices.
pub(crate) struct Edit {
    pub(crate) args: Vec<Value>,
    entries: Vec<(Value, Value, Value)>,
    version: u64,
    index: i64,
    phase: Phase,
}

impl Edit {
    pub(super) fn new(vm: &Vm, name: &str, args: &[Value]) -> Result<Self> {
        let count = match name {
            "%table-set" => 6,
            "%table-delete" => 3,
            _ => {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Unknown table operation",
                ));
            }
        };
        if args.len() != count {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Hashtable argument count mismatch",
            ));
        }
        let source = table_ref(vm, &args[0])?;
        source.charge_snapshot(vm)?;
        let index = vm
            .number_ref(&args[2])?
            .integer_ref()?
            .to_i64()
            .ok_or_else(|| assertion("Invalid table entry index"))?;
        let len = source.entries.len();
        // Leave one vacant slot for a new entry. Growing after the copy could
        // relocate all entries in the last slice.
        let extra = usize::from(count == 6 && index == -1 && len < MAX_ENTRIES);
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(len + extra)
            .map_err(|_| Error::allocation_failed("Hashtable copy workspace allocation failed"))?;
        let mut roots = Vec::new();
        roots
            .try_reserve_exact(count)
            .map_err(|_| Error::allocation_failed("Hashtable edit argument allocation failed"))?;
        roots.extend_from_slice(args);
        Ok(Self {
            args: roots,
            entries,
            version: source.version,
            index,
            phase: Phase::Copy,
        })
    }

    pub(crate) fn name(&self) -> &'static str {
        if self.args.len() == 6 {
            "%table-set"
        } else {
            "%table-delete"
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Bundle>> {
        let source = table_ref(vm, &self.args[0])?;
        check(source, self.version)?;
        let len = source.entries.len();
        match &mut self.phase {
            Phase::Copy => {
                let start = self.entries.len();
                let end = (start + BLOCK).min(len);
                for entry in &source.entries[start..end] {
                    vm.charge_work(0)?;
                    self.entries.push(entry.clone());
                }
                if end < len {
                    return Ok(None);
                }
                check(source, natural(vm, &self.args[1])?)?;
                if !source.mutable {
                    return Err(assertion("Cannot modify immutable hashtable"));
                }
                if self.index < -1 || self.index >= len as i64 {
                    return Err(assertion("Stale table entry index"));
                }
                if self.index == -1 && self.args.len() == 3 {
                    return return_bundle([Value::Unspecified]).map(Some);
                }
                if source.version == u64::MAX {
                    return Err(Error::try_message(
                        ErrorKind::Resource,
                        "Hashtable version limit exceeded",
                    ));
                }
                if self.index == -1 {
                    if len >= MAX_ENTRIES {
                        return Err(Error::try_message(
                            ErrorKind::Restriction,
                            "Hashtable entry limit exceeded",
                        ));
                    }
                    self.phase = Phase::Scan {
                        next: 0,
                        insertion: len,
                    };
                    return Ok(None);
                }
                let index = self.index as usize;
                if self.args.len() == 3 {
                    self.phase = Phase::Shift {
                        at: index,
                        target: len - 1,
                    };
                    return Ok(None);
                }
                self.entries[index].2 = self.args[5].clone();
            }
            Phase::Scan { next, insertion } => {
                let hash = vm.number_ref(&self.args[3])?;
                let end = (*next + BLOCK).min(len);
                // Match the JVM's first-seen bucket order and append within a bucket.
                while *next < end {
                    vm.charge_work(1)?;
                    let stored = vm.number_ref(&self.entries[*next].0)?;
                    *next += 1;
                    if crate::runtime_costs::equivalent(vm, stored, hash)? {
                        *insertion = *next;
                    }
                }
                if end < len {
                    return Ok(None);
                }
                crate::runtime_costs::reserve(vm, 0, 24)?;
                self.entries.push((
                    self.args[3].clone(),
                    self.args[4].clone(),
                    self.args[5].clone(),
                ));
                if *insertion < len {
                    self.phase = Phase::Shift {
                        at: len,
                        target: *insertion,
                    };
                    return Ok(None);
                }
            }
            Phase::Shift { at, target } => {
                for _ in 0..BLOCK {
                    if *at == *target {
                        break;
                    }
                    vm.charge_work(0)?;
                    let next = if *at < *target { *at + 1 } else { *at - 1 };
                    self.entries.swap(*at, next);
                    *at = next;
                }
                if *at != *target {
                    return Ok(None);
                }
                if self.args.len() == 3 {
                    self.entries.pop();
                }
            }
        }
        // Allocate the result before we commit so an allocation rejection is retryable.
        let result = return_bundle([Value::Unspecified])?;
        let mut table = Table {
            hash: source.hash.clone(),
            equivalence: source.equivalence.clone(),
            mutable: source.mutable,
            version: self.version,
            entries: Vec::new(),
        };
        write(&mut table)?;
        table.entries = core::mem::take(&mut self.entries);
        publish_table(vm, table, Some(&self.args[0]))?;
        Ok(Some(result))
    }

    pub(crate) fn retire_step(&mut self) -> bool {
        self.entries.pop().is_none() && self.args.pop().is_none()
    }

    pub(super) fn finish(mut self, vm: &mut Vm) -> Result<Value> {
        loop {
            match self.advance(vm) {
                Ok(Some(_)) => return Ok(Value::Unspecified),
                Ok(None) => continue,
                Err(error) => {
                    vm.retire_construction(ConstructionStorage::Entries(self.entries));
                    return Err(error);
                }
            }
        }
    }
}
