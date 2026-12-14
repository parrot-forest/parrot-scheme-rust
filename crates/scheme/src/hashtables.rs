use crate::{
    Error, ErrorKind, Number, Result,
    heap::{Object, Value},
    vm::Vm,
};
#[cfg(test)]
use alloc::vec;
use alloc::vec::Vec;
use num_traits::ToPrimitive;

mod text;
#[cfg(test)]
mod text_hash_tests;
pub(crate) use text::TextHash;
const MAX_ENTRIES: usize = 65_536;

pub(crate) const NAMES: &[&str] = &[
    "hashtable?",
    "hashtable-size",
    "hashtable-copy",
    "hashtable-clear!",
    "hashtable-keys",
    "hashtable-mutable?",
    "hashtable-equivalence-function",
    "hashtable-hash-function",
    "equal-hash",
    "string-hash",
    "string-ci-hash",
    "symbol-hash",
];
pub(crate) const INTERNAL: &[&str] = &[
    "%make-table",
    "%make-custom-table",
    "%table-info",
    "%table-field",
    "%table-check",
    "%table-set",
    "%table-delete",
    "%table-hash-code",
    "%table-entries",
];

/// A single collection primitive owns either two value columns or one copied table.
pub(crate) enum SnapshotStorage {
    Columns(Vec<Value>, Vec<Value>),
    Entries(Vec<(Value, Value, Value)>),
}
impl SnapshotStorage {
    pub(crate) fn needs_retirement(&self) -> bool {
        match self {
            Self::Columns(a, b) => a.len() + b.len() > 4,
            Self::Entries(entries) => entries.len() > 1,
        }
    }
    pub(crate) fn advance(&mut self) -> bool {
        match self {
            Self::Columns(a, b) => {
                let take = a.len().min(64);
                a.truncate(a.len() - take);
                b.truncate(b.len().saturating_sub(64 - take));
                a.is_empty() && b.is_empty()
            }
            Self::Entries(entries) => {
                entries.truncate(entries.len().saturating_sub(21));
                entries.is_empty()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    hash: Value,
    equivalence: Value,
    mutable: bool,
    version: u64,
    entries: Vec<(Value, Value, Value)>,
}
impl Table {
    pub(crate) fn retire_entries(&mut self) -> bool {
        for _ in 0..32 {
            if self.entries.pop().is_none() {
                return true;
            }
        }
        self.entries.is_empty()
    }

    fn charge_snapshot(&self, vm: &Vm) -> Result<()> {
        let len = self.entries.len() as u64;
        crate::runtime_costs::reserve(vm, len, 16 + len * 24)
    }

    pub(crate) fn debug_mutable(&self) -> bool {
        self.mutable
    }
    pub(crate) fn debug_revision(&self) -> u64 {
        self.version
    }
    pub(crate) fn debug_entries(&self) -> &[(Value, Value, Value)] {
        &self.entries
    }
    pub fn bytes(&self) -> usize {
        self.entries.capacity() * core::mem::size_of::<(Value, Value, Value)>()
    }
    pub(crate) fn trace_procedures(&self, out: &mut impl crate::gc_work::TraceSink<Value>) {
        out.push(self.hash.clone());
        out.push(self.equivalence.clone());
    }
    pub(crate) fn trace_entries(
        &self,
        start: usize,
        out: &mut impl crate::gc_work::TraceSink<Value>,
    ) -> Option<usize> {
        let end = (start + 16).min(self.entries.len());
        for (hash, key, value) in &self.entries[start..end] {
            out.extend([hash.clone(), key.clone(), value.clone()]);
        }
        (end < self.entries.len()).then_some(end)
    }
}
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn natural(vm: &Vm, v: &Value) -> Result<u64> {
    vm.number_ref(v)?
        .integer_ref()?
        .to_u64()
        .ok_or_else(|| assertion("Expected nonnegative integer"))
}
fn reserve_hint(vm: &Vm, value: Option<&Value>) -> Result<()> {
    let Some(value) = value else { return Ok(()) };
    let hint = vm.number_ref(value)?.integer_ref()?;
    if hint.sign() == num_bigint::Sign::Minus {
        return Err(Error::try_message(
            ErrorKind::Range,
            "Expected nonnegative hashtable capacity",
        ));
    }
    // Charge the reference bucket array; Rust stores only occupied entries.
    let entries = hint.to_usize().unwrap_or(MAX_ENTRIES).min(MAX_ENTRIES);
    let buckets = entries.max(1).next_power_of_two();
    crate::runtime_costs::reserve(vm, 0, 16 + 8 * buckets as u64)
}
fn table_ref<'a>(vm: &'a Vm, value: &Value) -> Result<&'a Table> {
    match vm.heap.get(value) {
        Ok(Object::Hashtable(table)) => Ok(table),
        _ => Err(assertion("Expected hashtable")),
    }
}
fn table(vm: &mut Vm, value: &Value) -> Result<Table> {
    let source = table_ref(vm, value)?;
    source.charge_snapshot(vm)?;
    let mut entries = Vec::new();
    entries
        .try_reserve_exact(source.entries.len())
        .map_err(|_| Error::allocation_failed("Hashtable copy workspace allocation failed"))?;
    for entry in &source.entries {
        if let Err(error) = vm.charge_work(0) {
            vm.retire_collection_snapshot(SnapshotStorage::Entries(entries));
            return Err(error);
        }
        entries.push(entry.clone());
    }
    Ok(Table {
        entries,
        hash: source.hash.clone(),
        equivalence: source.equivalence.clone(),
        mutable: source.mutable,
        version: source.version,
    })
}

fn enumerate(vm: &mut Vm, value: &Value, include_values: bool) -> Result<Value> {
    let mut keys = Vec::new();
    let mut values = Vec::new();
    let result = (|| {
        let table = table_ref(vm, value)?;
        table.charge_snapshot(vm)?;
        let reserve = |column: &mut Vec<Value>| {
            column.try_reserve_exact(table.entries.len()).map_err(|_| {
                Error::allocation_failed("Hashtable enumeration buffer allocation failed")
            })
        };
        reserve(&mut keys)?;
        if include_values {
            reserve(&mut values)?;
        }
        for (_, key, value) in &table.entries {
            vm.charge_work(0)?;
            keys.push(key.clone());
            if include_values {
                values.push(value.clone());
            }
        }
        let keys = vm.heap.alloc_vector(&mut keys, true)?;
        if !include_values {
            return Ok(keys);
        }
        let values = vm.heap.alloc_vector(&mut values, true)?;
        let pair = crate::vm::return_bundle([keys, values])?;
        vm.heap.alloc(Object::Vector(pair, true))
    })();
    vm.retire_collection_snapshot(SnapshotStorage::Columns(keys, values));
    result
}

/// A rejected operation owns the candidate. A successful replacement owns the old table.
fn publish_table(vm: &mut Vm, table: Table, target: Option<&Value>) -> Result<Value> {
    let mut object = Object::Hashtable(table);
    let result = match target {
        Some(target) => vm
            .heap
            .exchange_slot(target, &mut object)
            .map(|()| Value::Unspecified),
        None => vm.heap.alloc_retained(&mut object),
    };
    if let Object::Hashtable(table) = object {
        vm.retire_collection_snapshot(SnapshotStorage::Entries(table.entries));
    }
    result
}

fn check(t: &Table, version: u64) -> Result<()> {
    if t.version != version {
        Err(assertion(
            "Hashtable changed during callback or continuation reentry",
        ))
    } else {
        Ok(())
    }
}
fn write(t: &mut Table) -> Result<()> {
    if !t.mutable {
        return Err(assertion("Cannot modify immutable hashtable"));
    }
    t.version = t.version.checked_add(1).ok_or_else(|| {
        Error::try_message(ErrorKind::Resource, "Hashtable version limit exceeded")
    })?;
    Ok(())
}
fn add_scalar(vm: &Vm, hash: &mut u32, c: char) -> Result<()> {
    vm.charge_work(1)?;
    for unit in c.encode_utf16(&mut [0; 2]) {
        *hash = hash.wrapping_mul(31).wrapping_add(u32::from(*unit));
    }
    Ok(())
}
fn text_hash(vm: &Vm, chars: impl Iterator<Item = char>) -> Result<u32> {
    let mut hash = 0u32;
    for c in chars {
        add_scalar(vm, &mut hash, c)?;
    }
    Ok(hash)
}

fn integer_hash(vm: &Vm, number: &num_bigint::BigInt) -> Result<u32> {
    let mut hash = 0u32;
    for word in number.iter_u32_digits().rev() {
        vm.charge_work(1)?;
        hash = hash.wrapping_mul(31).wrapping_add(word);
    }
    Ok(if number.sign() == num_bigint::Sign::Minus {
        hash.wrapping_neg()
    } else {
        hash
    })
}

fn number_hash(vm: &Vm, number: &Number) -> Result<u32> {
    Ok(match number {
        Number::Exact(ratio) => integer_hash(vm, ratio.numer())?
            .wrapping_mul(31)
            .wrapping_add(integer_hash(vm, ratio.denom())?),
        Number::Inexact(value) => {
            let bits = value.to_bits();
            (bits ^ (bits >> 32)) as u32
        }
        Number::Complex(parts) => number_hash(vm, &parts.0)?
            .wrapping_mul(31)
            .wrapping_add(number_hash(vm, &parts.1)?),
    })
}

// Sample the same positions as the JVM, including both ends of a wide collection.
fn sample_index(position: usize, count: usize, length: usize) -> usize {
    if count <= 1 || count == length {
        return position;
    }
    // Scheme collection limits fit in u32. Use u64 for 32-bit targets.
    ((position as u64 * (length - 1) as u64) / (count - 1) as u64) as usize
}

const STRUCTURAL_HASH_BUDGET: usize = 4096;

// Count visits to the unfolded value so equal cycles and shared subgraphs hash alike.
fn structural(vm: &Vm, v: &Value, depth: u8, remaining: &mut usize) -> Result<u32> {
    vm.charge_work(1)?;
    if *remaining == 0 {
        return Ok(1);
    }
    *remaining -= 1;
    if depth == 0 {
        return Ok(1);
    }
    if let Value::Object(id) = v {
        let hash = match vm.heap.get(v)? {
            Object::Number(n) => number_hash(vm, n)?,
            Object::HostReference(reference) => reference.identity() as u32,
            Object::String(chars, _) => {
                let count = chars.len().min(*remaining);
                *remaining -= count;
                let mut hash = 0;
                for i in 0..count {
                    add_scalar(vm, &mut hash, chars[sample_index(i, count, chars.len())])?;
                }
                hash
            }
            Object::Bytevector(bytes, _) => {
                let count = bytes.len().min(*remaining);
                *remaining -= count;
                let mut hash = bytes.len() as u32;
                for i in 0..count {
                    vm.charge_work(1)?;
                    let byte = bytes[sample_index(i, count, bytes.len())];
                    hash = hash.wrapping_mul(31).wrapping_add(u32::from(byte));
                }
                hash
            }
            Object::Pair(..) | Object::PagedPair => {
                let (car, cdr, _) = vm.heap.pair_fields(v).expect("pair fields");
                structural(vm, car, depth - 1, remaining)?
                    .wrapping_mul(31)
                    .wrapping_add(structural(vm, &cdr, depth - 1, remaining)?)
                    .wrapping_add(7)
            }
            Object::Vector(items, _) => {
                let count = items.len().min(*remaining);
                let mut hash = items.len() as u32;
                for i in 0..count {
                    if *remaining == 0 {
                        break;
                    }
                    let item = &items[sample_index(i, count, items.len())];
                    hash = hash.wrapping_mul(31).wrapping_add(structural(
                        vm,
                        item,
                        depth - 1,
                        remaining,
                    )?);
                }
                hash
            }
            _ => *id as u32,
        };
        Ok(hash)
    } else {
        Ok(match v {
            Value::Symbol(s) => text_hash(vm, s.chars())?,
            Value::Character(c) => *c as u32,
            Value::Boolean(b) => u32::from(*b),
            Value::Nil => 31,
            Value::Unspecified => 37,
            Value::Primitive(s) => text_hash(vm, s.chars())?,
            Value::Host(id) => *id as u32,
            Value::NativeHost(id) => (*id as u32).wrapping_add(0x10000),
            Value::Object(_) => unreachable!(),
        })
    }
}
#[cfg(test)]
fn dispatch(vm: &mut Vm, name: &str, mut args: Vec<Value>) -> Result<crate::primitives::Action> {
    dispatch_retained(vm, name, &mut args)
}

pub(crate) fn dispatch_retained(
    vm: &mut Vm,
    name: &str,
    args: &mut Vec<Value>,
) -> Result<crate::primitives::Action> {
    match name {
        "string-hash" => TextHash::start(vm, "string-hash", args),
        "string-ci-hash" => TextHash::start(vm, "string-ci-hash", args),
        "symbol-hash" => TextHash::start(vm, "symbol-hash", args),
        _ => crate::primitives::Action::return_values([call_retained(vm, name, args)?]),
    }
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Value> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value> {
    let (min, max) = match name {
        "%make-table" | "%make-custom-table" => (2, 3),
        "%table-set" => (6, 6),
        "%table-delete" => (3, 3),
        "%table-check" => (3, 3),
        "%table-field" => (4, 4),
        "hashtable-copy" | "hashtable-clear!" => (1, 2),
        _ => (1, 1),
    };
    if !(min..=max).contains(&args.len()) {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Hashtable argument count mismatch",
        ));
    }
    if name == "hashtable?" {
        return Ok(Value::Boolean(matches!(
            vm.heap.get(&args[0]),
            Ok(Object::Hashtable(_))
        )));
    }
    if name == "%table-hash-code" {
        let n = vm.number_ref(&args[0])?.integer_ref()?;
        if n.sign() == num_bigint::Sign::Minus {
            return Err(assertion("Hash procedure returned negative integer"));
        }
        return Ok(args[0].clone());
    }
    if name == "equal-hash" {
        let mut remaining = STRUCTURAL_HASH_BUDGET;
        let h = structural(vm, &args[0], 32, &mut remaining)?;
        return vm.num(Number::integer(i64::from(h)));
    }
    if matches!(name, "%make-table" | "%make-custom-table") {
        if name == "%make-custom-table" || args[0] != Value::Boolean(false) {
            crate::primitives::check_procedure(vm, &args[0])?;
        }
        crate::primitives::check_procedure(vm, &args[1])?;
        reserve_hint(vm, args.get(2))?;
        return vm.heap.alloc(Object::Hashtable(Table {
            hash: args[0].clone(),
            equivalence: args[1].clone(),
            mutable: true,
            version: 0,
            entries: Vec::new(),
        }));
    }
    if matches!(
        name,
        "hashtable-size"
            | "hashtable-mutable?"
            | "hashtable-hash-function"
            | "hashtable-equivalence-function"
            | "%table-info"
            | "%table-field"
            | "%table-check"
    ) {
        vm.charge_work(0)?;
        let table = table_ref(vm, &args[0])?;
        return match name {
            "hashtable-size" => {
                let size = table.entries.len();
                vm.num(Number::integer(size as i64))
            }
            "hashtable-mutable?" => Ok(Value::Boolean(table.mutable)),
            "hashtable-hash-function" => Ok(table.hash.clone()),
            "hashtable-equivalence-function" => Ok(table.equivalence.clone()),
            "%table-info" => {
                let hash = table.hash.clone();
                let equivalence = table.equivalence.clone();
                let version = table.version;
                let length = table.entries.len();
                vm.check_vector_allocation(4)?;
                let mut fields = Vec::new();
                fields
                    .try_reserve_exact(4)
                    .map_err(|_| Error::allocation_failed("Hashtable header allocation failed"))?;
                let version = vm.num(Number::Exact(num_rational::BigRational::from_integer(
                    version.into(),
                )))?;
                let length = vm.num(Number::integer(length as i64))?;
                fields.extend([hash, equivalence, version, length]);
                vm.heap.alloc(Object::Vector(fields, false))
            }
            "%table-field" => {
                vm.charge_work(1)?;
                check(table, natural(vm, &args[1])?)?;
                let index = usize::try_from(natural(vm, &args[2])?)
                    .map_err(|_| assertion("Invalid table entry index"))?;
                let entry = table
                    .entries
                    .get(index)
                    .ok_or_else(|| assertion("Stale table entry index"))?;
                match natural(vm, &args[3])? {
                    0 => Ok(entry.0.clone()),
                    1 => Ok(entry.1.clone()),
                    2 => Ok(entry.2.clone()),
                    _ => Err(assertion("Invalid table entry field")),
                }
            }
            _ => {
                check(table, natural(vm, &args[1])?)?;
                if args[2].truth() && !table.mutable {
                    return Err(assertion("Cannot modify immutable hashtable"));
                }
                Ok(Value::Unspecified)
            }
        };
    }
    if name == "hashtable-clear!" {
        let original = table_ref(vm, &args[0])?;
        if !original.mutable {
            return Err(assertion("Cannot modify immutable hashtable"));
        }
        reserve_hint(vm, args.get(1))?;
        let mut empty = Table {
            hash: original.hash.clone(),
            equivalence: original.equivalence.clone(),
            mutable: true,
            version: original.version,
            entries: Vec::new(),
        };
        write(&mut empty)?;
        return publish_table(vm, empty, Some(&args[0]));
    }
    if matches!(name, "hashtable-keys" | "%table-entries") {
        return enumerate(vm, &args[0], name == "%table-entries");
    }
    let mut t = table(vm, &args[0])?;
    if name == "hashtable-copy" {
        t.mutable = args.get(1).is_some_and(Value::truth);
        t.version = 0;
        return publish_table(vm, t, None);
    }
    match edit_entries(vm, &mut t, name, args) {
        Ok(true) => publish_table(vm, t, Some(&args[0])),
        result => {
            vm.retire_collection_snapshot(SnapshotStorage::Entries(t.entries));
            result.map(|_| Value::Unspecified)
        }
    }
}

fn edit_entries(vm: &Vm, t: &mut Table, name: &str, args: &[Value]) -> Result<bool> {
    if !matches!(name, "%table-set" | "%table-delete") {
        return Err(Error::try_message(
            ErrorKind::State,
            "Unknown table operation",
        ));
    }
    check(t, natural(vm, &args[1])?)?;
    if !t.mutable {
        return Err(assertion("Cannot modify immutable hashtable"));
    }
    let index = vm
        .number_ref(&args[2])?
        .integer_ref()?
        .to_i64()
        .ok_or_else(|| assertion("Invalid table entry index"))?;
    if index < -1 || index >= t.entries.len() as i64 {
        return Err(assertion("Stale table entry index"));
    }
    if name == "%table-delete" && index == -1 {
        return Ok(false);
    }
    write(t)?;
    if name == "%table-set" {
        let entry = (args[3].clone(), args[4].clone(), args[5].clone());
        if index < 0 {
            if t.entries.len() >= MAX_ENTRIES {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Hashtable entry limit exceeded",
                ));
            }
            // 保持冻结实现按hash桶首次出现、桶内按插入次序枚举的行为。
            let hash = vm.number_ref(&entry.0)?;
            let mut insertion = t.entries.len();
            for (i, (stored, _, _)) in t.entries.iter().enumerate() {
                vm.charge_work(1)?;
                if crate::runtime_costs::equivalent(vm, vm.number_ref(stored)?, hash)? {
                    insertion = i + 1;
                }
            }
            crate::runtime_costs::reserve(vm, 0, 24)?;
            t.entries.try_reserve(1).map_err(|_| {
                Error::allocation_failed("Hashtable insertion workspace allocation failed")
            })?;
            t.entries.insert(insertion, entry);
        } else {
            t.entries[index as usize].2 = args[5].clone();
        }
    } else if index >= 0 {
        t.entries.remove(index as usize);
    }
    Ok(true)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn snapshot_fixture(vm: &mut Vm, width: usize, marker: Value) -> Result<Value> {
    let hash = vm.num(Number::integer(0))?;
    vm.heap.alloc(Object::Hashtable(Table {
        hash: Value::Boolean(false),
        equivalence: Value::Primitive("eqv?"),
        mutable: true,
        version: 0,
        entries: alloc::vec![(hash, marker.clone(), marker); width],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, ResourceLimits, resources::ResourceBudget};

    fn ownership_table(vm: &mut Vm, count: usize, hash: Value) -> Value {
        vm.heap
            .alloc(Object::Hashtable(Table {
                hash: Value::Boolean(false),
                equivalence: Value::Primitive("eqv?"),
                mutable: true,
                version: 0,
                entries: vec![(hash, Value::Boolean(false), Value::Boolean(true)); count],
            }))
            .unwrap()
    }
    fn ownership_budget(vm: &mut Vm, allocation: u64, work: u64) {
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: allocation,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        ));
    }
    #[test]
    fn ownership_copy_reserves_before_copying_table_entries() {
        let mut vm = Vm::default();
        let hash = vm.num(Number::integer(1)).unwrap();
        let value = ownership_table(&mut vm, 256, hash);
        ownership_budget(&mut vm, 1024, 1_000_000);
        let error = table(&mut vm, &value).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        assert_eq!(table_ref(&vm, &value).unwrap().entries.len(), 256);
    }
    #[test]
    fn structural_hash_needs_no_memo_allocation() {
        let mut vm = Vm::default();
        let value = vm
            .heap
            .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
            .unwrap();
        ownership_budget(&mut vm, 1, 1_000_000);
        assert_eq!(structural(&vm, &value, 32, &mut 1000).unwrap(), 69);
    }
    #[test]
    fn ownership_string_ci_hash_reserves_case_fold_workspace() {
        let mut vm = Vm::default();
        let value = vm
            .heap
            .alloc(Object::String(vec!['A'; 10000], true))
            .unwrap();
        ownership_budget(&mut vm, 1024, 1_000_000);
        let error = dispatch(&mut vm, "string-ci-hash", vec![value])
            .err()
            .expect("fold budget");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
    }
    #[test]
    fn ownership_bucket_hash_comparison_obeys_work_budget() {
        use num_bigint::BigInt;
        use num_rational::BigRational;
        let mut vm = Vm::default();
        let hash = vm
            .num(Number::Exact(BigRational::from_integer(
                BigInt::from(1u8) << 10000,
            )))
            .unwrap();
        let value = ownership_table(&mut vm, 1, hash.clone());
        let version = vm.num(Number::integer(0)).unwrap();
        let index = vm.num(Number::integer(-1)).unwrap();
        let new_hash = vm
            .num(Number::Exact(BigRational::from_integer(
                BigInt::from(1u8) << 10000,
            )))
            .unwrap();
        ownership_budget(&mut vm, 1 << 20, 100);
        let error = call(
            &mut vm,
            "%table-set",
            vec![
                value.clone(),
                version,
                index,
                new_hash,
                Value::Boolean(true),
                Value::Boolean(false),
            ],
        )
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Work"));
        assert_eq!(table_ref(&vm, &value).unwrap().entries.len(), 1);
        assert_eq!(table_ref(&vm, &value).unwrap().version, 0);
    }

    #[test]
    fn lookup_header_and_fields_fit_a_fixed_budget_for_a_full_table() {
        let mut vm = Vm::default();
        let zero = vm.num(Number::integer(0)).unwrap();
        let one = vm.num(Number::integer(1)).unwrap();
        let two = vm.num(Number::integer(2)).unwrap();
        let last = vm.num(Number::integer(65535)).unwrap();
        let table = ownership_table(&mut vm, 65536, zero.clone());
        ownership_budget(&mut vm, 1024, 16);
        let header = call(&mut vm, "%table-info", vec![table.clone()]).unwrap();
        let Ok(Object::Vector(fields, false)) = vm.heap.get(&header) else {
            panic!("expected immutable lookup header")
        };
        assert_eq!(vm.number_ref(&fields[3]).unwrap(), &Number::integer(65536));
        let usage = vm.resources().allocation_bytes;
        let live = vm.heap.live;
        for (field, expected) in [
            (zero.clone(), zero.clone()),
            (one, Value::Boolean(false)),
            (two, Value::Boolean(true)),
        ] {
            assert_eq!(
                call(
                    &mut vm,
                    "%table-field",
                    vec![table.clone(), zero.clone(), last.clone(), field]
                )
                .unwrap(),
                expected
            );
        }
        assert_eq!(vm.resources().allocation_bytes, usage);
        assert_eq!(vm.heap.live, live);
    }

    #[test]
    fn lookup_field_rejects_stale_versions_and_out_of_range_indices() {
        let mut vm = Vm::default();
        let zero = vm.num(Number::integer(0)).unwrap();
        let one = vm.num(Number::integer(1)).unwrap();
        let table = ownership_table(&mut vm, 1, zero.clone());
        for (version, index) in [(one.clone(), zero.clone()), (zero.clone(), one)] {
            let error = call(
                &mut vm,
                "%table-field",
                vec![table.clone(), version, index, zero.clone()],
            )
            .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Assertion);
        }
        vm.cancellation = Cancellation::after_polls(0).0;
        let error = call(
            &mut vm,
            "%table-field",
            vec![table, zero.clone(), zero.clone(), zero],
        )
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
    }

    #[test]
    fn metadata_queries_do_not_copy_or_scan_table_entries() {
        let mut vm = Vm::default();
        let zero = vm.num(Number::integer(0)).unwrap();
        let table = vm
            .heap
            .alloc(Object::Hashtable(Table {
                hash: Value::Boolean(false),
                equivalence: Value::Primitive("eq?"),
                mutable: true,
                version: 0,
                entries: vec![(zero.clone(), zero.clone(), zero.clone()); 65536],
            }))
            .unwrap();
        let budget = ResourceBudget::new(ResourceLimits {
            allocation_bytes: 4096,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 1,
        })
        .unwrap();
        vm.heap.budget = Some(budget.clone());
        for (name, expected) in [
            ("hashtable-mutable?", Value::Boolean(true)),
            ("hashtable-hash-function", Value::Boolean(false)),
            ("hashtable-equivalence-function", Value::Primitive("eq?")),
        ] {
            assert_eq!(call(&mut vm, name, vec![table.clone()]).unwrap(), expected);
        }
        let size = call(&mut vm, "hashtable-size", vec![table.clone()]).unwrap();
        assert_eq!(vm.number_ref(&size).unwrap(), &Number::integer(65536));
        assert_eq!(
            call(
                &mut vm,
                "%table-check",
                vec![table.clone(), zero, Value::Boolean(true)]
            )
            .unwrap(),
            Value::Unspecified
        );
        assert_eq!(budget.usage().work_units, 0);
        vm.cancellation = Cancellation::after_polls(0).0;
        assert_eq!(
            call(&mut vm, "hashtable-size", vec![table])
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
    }

    #[test]
    fn stable_hash_values_follow_the_frozen_jvm() {
        let mut vm = Vm::default();
        for (source, expected) in [
            ("(string-hash \"\")", "0"),
            ("(string-hash \"abc\")", "96354"),
            ("(string-hash \"\\x1f600;\")", "1772899"),
            ("(symbol-hash 'abc)", "96354"),
            ("(equal-hash 18446744073709551616)", "29792"),
            ("(equal-hash -2/3)", "4294967237"),
            ("(equal-hash 1.0)", "1072693248"),
            ("(equal-hash 1+2i)", "1055"),
            ("(equal-hash '(1 . 2))", "1062"),
            ("(equal-hash '#(1 2))", "2977"),
            ("(equal-hash #vu8(1 255))", "2208"),
        ] {
            assert_eq!(vm.eval(source).unwrap().values, [expected], "{source}");
        }
    }

    #[test]
    fn hash_depth_boundary_and_shared_cycle_unfolding_are_consistent() {
        let mut vm = Vm::default();
        assert_eq!(
            structural(&vm, &Value::Character('x'), 0, &mut 1).unwrap(),
            1
        );
        assert_eq!(vm.eval("(let ((a (cons 7 0)) (b (cons 7 0)) (c (cons 7 0))) (set-cdr! a a) (set-cdr! b c) (set-cdr! c b) (= (equal-hash a) (equal-hash b)))").unwrap().values, ["#t"]);
    }

    #[test]
    fn structural_hash_budget_samples_first_and_last_byte() {
        let mut vm = Vm::default();
        let mut bytes = vec![0; 262144];
        bytes[0] = 5;
        bytes[1] = 17;
        bytes[262143] = 9;
        let value = vm.heap.alloc(Object::Bytevector(bytes, false)).unwrap();
        let mut remaining = 3;
        assert_eq!(
            structural(&vm, &value, 32, &mut remaining).unwrap(),
            (262144u32 * 31 + 5) * 31 + 9
        );
        assert_eq!(remaining, 0);
        assert_eq!(structural(&vm, &value, 32, &mut remaining).unwrap(), 1);
    }

    #[test]
    fn collector_visits_last_hash_key_and_value_in_bounded_batches() {
        let mut heap = crate::heap::Heap::new(16, 2_000_000);
        let mut pair = || {
            heap.alloc(Object::Pair(Value::Nil, Value::Nil, false))
                .unwrap()
        };
        let garbage = pair();
        let held = [pair(), pair(), pair(), pair(), pair()];
        let mut table = Table {
            hash: held[0].clone(),
            equivalence: held[1].clone(),
            mutable: true,
            version: 0,
            entries: vec![(Value::Nil, Value::Nil, Value::Nil); 4096],
        };
        table
            .entries
            .push((held[2].clone(), held[3].clone(), held[4].clone()));
        let mut start = 0;
        let mut seen = 0;
        let mut batch = Vec::new();
        loop {
            batch.clear();
            let next = table.trace_entries(start, &mut batch);
            assert!(batch.len() <= 48);
            seen += batch.len();
            if let Some(next) = next {
                start = next;
            } else {
                break;
            }
        }
        assert_eq!(seen, 3 * 4097);
        assert_eq!(batch, held[2..]);
        let table = heap.alloc(Object::Hashtable(table)).unwrap();
        heap.collect(vec![table]);
        assert!(held.iter().all(|v| heap.get(v).is_ok()));
        assert!(heap.get(&garbage).is_err());
    }

    #[test]
    fn full_table_rejects_insert_without_mutation_and_allows_update() {
        let mut vm = Vm::default();
        let zero = vm.num(Number::integer(0)).unwrap();
        let table = vm
            .heap
            .alloc(Object::Hashtable(Table {
                hash: Value::Boolean(false),
                equivalence: Value::Primitive("eq?"),
                mutable: true,
                version: 0,
                entries: vec![(zero.clone(), Value::Boolean(false), Value::Boolean(false)); 65536],
            }))
            .unwrap();
        let missing = vm.num(Number::integer(-1)).unwrap();
        let args = vec![
            table.clone(),
            zero.clone(),
            missing,
            zero.clone(),
            Value::Boolean(true),
            Value::Boolean(true),
        ];
        assert_eq!(
            call(&mut vm, "%table-set", args).unwrap_err().kind,
            ErrorKind::Restriction
        );
        let Object::Hashtable(original) = vm.heap.get(&table).unwrap() else {
            panic!("missing table")
        };
        assert_eq!(original.version, 0);
        assert_eq!(original.entries.len(), 65536);
        call(
            &mut vm,
            "%table-set",
            vec![
                table.clone(),
                zero.clone(),
                zero.clone(),
                zero,
                Value::Boolean(false),
                Value::Boolean(true),
            ],
        )
        .unwrap();
        let Object::Hashtable(updated) = vm.heap.get(&table).unwrap() else {
            panic!("missing table")
        };
        assert_eq!(updated.version, 1);
        assert_eq!(updated.entries.len(), 65536);
        assert_eq!(updated.entries[0].2, Value::Boolean(true));
    }
}
