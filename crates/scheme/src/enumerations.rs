use crate::vm::construction::ConstructionStorage;
use crate::{
    Error, ErrorKind, Number, Result,
    heap::{Object, Value},
    vm::Vm,
};
use alloc::vec::Vec;

pub(crate) const NAMES: &[&str] = &[
    "make-enumeration",
    "enum-set-universe",
    "enum-set->list",
    "enum-set-member?",
    "enum-set-subset?",
    "enum-set=?",
    "enum-set-union",
    "enum-set-intersection",
    "enum-set-difference",
    "enum-set-complement",
    "enum-set-projection",
];
pub(crate) const INTERNAL: &[&str] = &["%enum-check", "%enum-create", "%enum-index"];

fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn set<'a>(vm: &'a Vm, value: &Value) -> Result<(Value, &'a [bool])> {
    match vm.heap.get(value) {
        Ok(Object::Enumeration { universe, members }) => Ok((universe.clone(), members)),
        _ => Err(assertion("Expected enumeration set")),
    }
}
fn symbols<'a>(vm: &'a Vm, universe: &Value) -> Result<&'a [Value]> {
    match vm.heap.get(universe)? {
        Object::Vector(names, _) => Ok(names),
        _ => Err(assertion("Invalid enumeration universe")),
    }
}
fn symbol_list_into(vm: &Vm, value: &Value, names: &mut Vec<Value>) -> Result<()> {
    vm.append_elements(value, names).map_err(|error| {
        if error.kind == ErrorKind::Type {
            assertion("Expected proper symbol list")
        } else {
            error
        }
    })?;
    for name in names.iter() {
        vm.charge_work(1)?;
        if !matches!(name, Value::Symbol(_)) {
            return Err(assertion("Expected symbol in enumeration list"));
        }
    }
    Ok(())
}
fn find_symbol(vm: &Vm, names: &[Value], needle: &Value) -> Result<Option<usize>> {
    for (i, name) in names.iter().enumerate() {
        if crate::primitives::eqv(vm, name, needle)? {
            return Ok(Some(i));
        }
    }
    Ok(None)
}
fn member_buffer(vm: &Vm, size: usize) -> Result<Vec<bool>> {
    vm.check_allocation(size, 1)?;
    let mut members = Vec::new();
    members
        .try_reserve_exact(size)
        .map_err(|_| Error::allocation_failed("Enumeration member allocation failed"))?;
    Ok(members)
}
fn relation(vm: &Vm, first: &Value, second: &Value, equality: bool) -> Result<bool> {
    let (left, a) = set(vm, first)?;
    let (right, b) = set(vm, second)?;
    if a.len() > b.len() || (equality && a.len() != b.len()) {
        return Ok(false);
    }
    let names = symbols(vm, &left)?;
    let other = symbols(vm, &right)?;
    for (i, name) in names.iter().enumerate() {
        vm.charge_work(1)?;
        let j = if left == right {
            i
        } else if let Some(j) = find_symbol(vm, other, name)? {
            j
        } else {
            return Ok(false);
        };
        if (a[i] && !b[j]) || (equality && a[i] != b[j]) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Value> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value> {
    let count = if matches!(
        name,
        "make-enumeration"
            | "enum-set-universe"
            | "enum-set->list"
            | "enum-set-complement"
            | "%enum-check"
    ) {
        1
    } else {
        2
    };
    if args.len() != count {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Enumeration argument count mismatch",
        ));
    }
    vm.charge_work(0)?;
    if name == "make-enumeration" {
        let mut input = Vec::new();
        let mut names = Vec::new();
        let result = (|| {
            symbol_list_into(vm, &args[0], &mut input)?;
            // The index borrows validated spellings. Only the output column owns
            // another reference to each first occurrence.
            let mut seen = hashbrown::HashTable::<(u64, &str)>::new();
            for symbol in &input {
                vm.charge_work(1)?;
                let Value::Symbol(spelling) = symbol else {
                    unreachable!()
                };
                use sha2::{Digest, Sha256};
                let digest = Sha256::digest(spelling.as_bytes());
                let hash = u64::from_le_bytes(digest[..8].try_into().expect("eight hash bytes"));
                if seen
                    .find(hash, |entry| entry.1 == spelling.as_ref())
                    .is_some()
                {
                    continue;
                }
                if names.len() == 65536 {
                    return Err(Error::try_message(
                        ErrorKind::Restriction,
                        "Enumeration universe limit exceeded",
                    ));
                }
                seen.try_reserve(1, |entry| entry.0).map_err(|_| {
                    Error::allocation_failed("Enumeration symbol index allocation failed")
                })?;
                seen.insert_unique(hash, (hash, spelling.as_ref()), |entry| entry.0);
                vm.check_vector_allocation(names.len() + 1)?;
                names.try_reserve(1).map_err(|_| {
                    Error::allocation_failed("Enumeration universe allocation failed")
                })?;
                names.push(symbol.clone());
            }
            let mut members = member_buffer(vm, names.len())?;
            vm.charge_work(names.len() as u64)?;
            members.resize(names.len(), true);
            let universe = vm.heap.alloc_vector(&mut names, false)?;
            vm.heap.alloc(Object::Enumeration { universe, members })
        })();
        vm.retire_construction(ConstructionStorage::Columns(input, names));
        return result;
    }
    let index = usize::from(name == "enum-set-member?");
    let (universe, members) = set(vm, &args[index])?;
    let names = symbols(vm, &universe)?;
    match name {
        "%enum-check" => Ok(args[0].clone()),
        "%enum-create" => {
            let mut selected = member_buffer(vm, names.len())?;
            vm.charge_work(names.len() as u64)?;
            selected.resize(names.len(), false);
            let mut input = Vec::new();
            let result: Result<()> = (|| {
                symbol_list_into(vm, &args[1], &mut input)?;
                for name in &input {
                    let i = find_symbol(vm, names, name)?
                        .ok_or_else(|| assertion("Symbol outside enumeration universe"))?;
                    selected[i] = true;
                }
                Ok(())
            })();
            vm.retire_construction(ConstructionStorage::Columns(input, Vec::new()));
            result?;
            vm.heap.alloc(Object::Enumeration {
                universe,
                members: selected,
            })
        }
        "%enum-index" => {
            if !matches!(&args[1], Value::Symbol(_)) {
                return Err(assertion("Expected symbol"));
            }
            match find_symbol(vm, names, &args[1])? {
                Some(i) => vm.num(Number::integer(i as i64)),
                None => Ok(Value::Boolean(false)),
            }
        }
        "enum-set-member?" => {
            if !matches!(&args[0], Value::Symbol(_)) {
                return Err(assertion("Expected enumeration symbol"));
            }
            let found = find_symbol(vm, names, &args[0])?;
            Ok(Value::Boolean(found.is_some_and(|i| members[i])))
        }
        "enum-set->list" => {
            let mut result = Value::Nil;
            for i in (0..members.len()).rev() {
                vm.charge_work(1)?;
                if set(vm, &args[0])?.1[i] {
                    let symbol = symbols(vm, &universe)?[i].clone();
                    result = vm.heap.alloc(Object::Pair(symbol, result, true))?;
                }
            }
            Ok(result)
        }
        "enum-set-subset?" | "enum-set=?" => Ok(Value::Boolean(relation(
            vm,
            &args[0],
            &args[1],
            name == "enum-set=?",
        )?)),
        "enum-set-universe" | "enum-set-complement" => {
            let mut selected = member_buffer(vm, members.len())?;
            for &present in members {
                vm.charge_work(1)?;
                selected.push(name == "enum-set-universe" || !present);
            }
            vm.heap.alloc(Object::Enumeration {
                universe,
                members: selected,
            })
        }
        _ => {
            let (other_universe, other_members) = set(vm, &args[1])?;
            if name != "enum-set-projection" && universe != other_universe {
                return Err(assertion("Enumeration sets have different types"));
            }
            let mut selected = member_buffer(vm, other_members.len())?;
            for (i, other_name) in symbols(vm, &other_universe)?.iter().enumerate() {
                vm.charge_work(1)?;
                let value = if universe != other_universe {
                    find_symbol(vm, names, other_name)?.is_some_and(|j| members[j])
                } else {
                    match name {
                        "enum-set-projection" => members[i],
                        "enum-set-union" => members[i] || other_members[i],
                        "enum-set-intersection" => members[i] && other_members[i],
                        _ => members[i] && !other_members[i],
                    }
                };
                selected.push(value);
            }
            vm.heap.alloc(Object::Enumeration {
                universe: other_universe,
                members: selected,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, ResourceLimits, resources::ResourceBudget};
    use alloc::{format, vec};

    fn fixture(vm: &mut Vm, names: Vec<Value>, members: Vec<bool>) -> Value {
        let universe = vm.heap.alloc(Object::Vector(names, false)).unwrap();
        vm.heap
            .alloc(Object::Enumeration { universe, members })
            .unwrap()
    }

    fn query_budget(vm: &mut Vm, work: u64) {
        vm.heap.budget = Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: 1 << 20,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        );
    }

    #[test]
    fn late_membership_and_index_spend_work_without_consuming_the_set() {
        let mut vm = Vm::default();
        let names: Vec<_> = (0..512)
            .map(|i| Value::Symbol(format!("n{i}").into()))
            .collect();
        let last = names.last().unwrap().clone();
        let set = fixture(&mut vm, names, vec![true; 512]);
        for (name, args) in [
            ("enum-set-member?", vec![last.clone(), set.clone()]),
            ("%enum-index", vec![set.clone(), last.clone()]),
        ] {
            query_budget(&mut vm, 5);
            assert!(
                matches!(call(&mut vm, name, args.clone()), Err(e) if e.kind == ErrorKind::Resource),
                "{name}"
            );
            vm.heap.budget = None;
            assert!(call(&mut vm, name, args).is_ok());
        }
    }

    #[test]
    fn distinct_long_symbol_spellings_are_metered_in_membership() {
        let mut vm = Vm::default();
        let symbol = || Value::Symbol("界".repeat(2048).as_str().into());
        let set = fixture(&mut vm, vec![symbol()], vec![true]);
        query_budget(&mut vm, 4);
        assert!(
            matches!(call(&mut vm, "enum-set-member?", vec![symbol(),set.clone()]), Err(e) if e.kind == ErrorKind::Resource)
        );
        vm.heap.budget = None;
        assert_eq!(
            call(&mut vm, "enum-set-member?", vec![symbol(), set]).unwrap(),
            Value::Boolean(true)
        );
    }

    #[test]
    fn cross_universe_queries_observe_cancellation_and_preserve_inputs() {
        let mut vm = Vm::default();
        let names: Vec<_> = (0..96)
            .map(|i| Value::Symbol(format!("s{i}").into()))
            .collect();
        let a = fixture(&mut vm, names.clone(), vec![true; 96]);
        let b = fixture(&mut vm, names.into_iter().rev().collect(), vec![true; 96]);
        for name in ["enum-set-subset?", "enum-set=?", "enum-set-projection"] {
            vm.cancellation = Cancellation::after_polls(7).0;
            let args = vec![a.clone(), b.clone()];
            assert!(
                matches!(call(&mut vm, name, args.clone()), Err(e) if e.kind == ErrorKind::Cancelled),
                "{name}"
            );
            vm.cancellation = Cancellation::default();
            let value = call(&mut vm, name, args).unwrap();
            if name == "enum-set-projection" {
                assert_eq!(set(&vm, &value).unwrap().1, [true; 96]);
            } else {
                assert_eq!(value, Value::Boolean(true));
            }
        }
    }

    #[test]
    fn universe_limit_applies_to_distinct_symbols_in_first_occurrence_order() {
        let mut vm = Vm::default();
        let names: Vec<_> = (0..65536)
            .map(|i| Value::Symbol(format!("s{i}").into()))
            .collect();
        let values = vm.list(&names, Value::Nil, true).unwrap();
        let duplicate = vm.list(&[names[0].clone()], values.clone(), true).unwrap();
        let full = call(&mut vm, "make-enumeration", vec![duplicate]).unwrap();
        let (universe, members) = set(&vm, &full).unwrap();
        assert_eq!(members.len(), 65536);
        let Object::Vector(stored, _) = vm.heap.get(&universe).unwrap() else {
            panic!("missing universe")
        };
        assert_eq!(stored, &names);
        let overflow = vm
            .list(&[Value::Symbol("overflow".into())], values, true)
            .unwrap();
        assert_eq!(
            call(&mut vm, "make-enumeration", vec![overflow])
                .unwrap_err()
                .kind,
            ErrorKind::Restriction
        );
        assert_eq!(set(&vm, &full).unwrap().1.len(), 65536);
    }

    #[test]
    fn symbol_list_preserves_cancellation_and_resource_failures() {
        let mut vm = Vm::default();
        let list = vm
            .list(&vec![Value::Symbol("a".into()); 128], Value::Nil, true)
            .unwrap();
        vm.cancellation = Cancellation::after_polls(40).0;
        assert_eq!(
            call(&mut vm, "make-enumeration", vec![list.clone()])
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        vm.cancellation = Cancellation::default();
        vm.heap.budget = Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: 4096,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: 39,
            })
            .unwrap(),
        );
        assert_eq!(
            call(&mut vm, "make-enumeration", vec![list.clone()])
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        vm.heap.budget = None;
        let full = call(&mut vm, "make-enumeration", vec![list]).unwrap();
        assert_eq!(set(&vm, &full).unwrap().1, [true]);
        assert_eq!(
            call(&mut vm, "make-enumeration", vec![Value::Boolean(false)])
                .unwrap_err()
                .kind,
            ErrorKind::Assertion
        );
    }
}
