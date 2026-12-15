//! Exercise table and enumeration primitives with the failing allocator enabled only at dispatch.
use super::Vm;
use crate::{ErrorKind, Result, heap::Value};
use alloc::{vec, vec::Vec};
use triomphe::Arc;

pub struct CollectionSnapshotProbe {
    vm: Vm,
    primitive: &'static str,
    args: Vec<Value>,
    marker: Arc<str>,
}

impl CollectionSnapshotProbe {
    pub fn new(kind: usize, width: usize) -> Result<Self> {
        let mut vm = Vm::default();
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        let marker = Arc::<str>::from("snapshot-marker");
        let symbol = Value::Symbol(marker.clone().into());
        let (primitive, args) = match kind {
            0 => {
                let list = vm.list(&vec![symbol; width], Value::Nil, true)?;
                ("make-enumeration", vec![list])
            }
            1..=4 => {
                let table = crate::hashtables::snapshot_fixture(&mut vm, width, symbol)?;
                (
                    [
                        "hashtable-keys",
                        "%table-entries",
                        "hashtable-copy",
                        "hashtable-clear!",
                    ][kind - 1],
                    vec![table],
                )
            }
            5 | 6 => {
                let table = crate::hashtables::snapshot_fixture(&mut vm, width, symbol)?;
                let zero = vm.num(crate::Number::integer(0))?;
                if kind == 5 {
                    let new = vm.num(crate::Number::integer(-1))?;
                    (
                        "%table-set",
                        vec![
                            table,
                            zero.clone(),
                            new,
                            zero,
                            Value::Boolean(true),
                            Value::Nil,
                        ],
                    )
                } else {
                    ("%table-delete", vec![table, zero.clone(), zero])
                }
            }
            7 => {
                let list = vm.list(&vec![symbol; width], Value::Nil, true)?;
                let set = crate::enumerations::call_retained(
                    &mut vm,
                    "make-enumeration",
                    core::slice::from_ref(&list),
                )?;
                vm.drain_execution_retirement(None)?;
                ("%enum-create", vec![set, list])
            }
            8 | 9 => {
                let inner = if kind == 8 {
                    vm.heap.alloc(crate::heap::Object::Vector(
                        vec![symbol.clone(); width].into(),
                        false,
                    ))?
                } else {
                    vm.list(&vec![symbol.clone(); width], Value::Nil, true)?
                };
                let mut items = vec![symbol; width];
                items.push(inner);
                let outer = vm
                    .heap
                    .alloc(crate::heap::Object::Vector(items.into(), false))?;
                ("syntax->datum", vec![outer])
            }
            _ => unreachable!(),
        };
        vm.heap.prepare_vector_allocation_probe()?;
        Ok(Self {
            vm,
            primitive,
            args,
            marker,
        })
    }

    pub fn perform(&mut self) -> Result<()> {
        if self.primitive == "syntax->datum" {
            crate::syntax::call_retained(&mut self.vm, self.primitive, &self.args)?;
        } else if matches!(self.primitive, "make-enumeration" | "%enum-create") {
            crate::enumerations::call_retained(&mut self.vm, self.primitive, &self.args)?;
        } else {
            crate::hashtables::call_retained(&mut self.vm, self.primitive, &self.args)?;
        }
        Ok(())
    }
    /// Drive the same native work and result allocation as a sliced dispatch.
    #[cfg(feature = "test-support")]
    pub fn perform_scheduled(&mut self) -> Result<()> {
        let action =
            crate::hashtables::dispatch_retained(&mut self.vm, self.primitive, &mut self.args)?;
        let crate::primitives::Action::Work(mut work) = action else {
            panic!("expected a wide snapshot");
        };
        loop {
            let result = work.advance(&mut self.vm, &mut None);
            if matches!(result, Ok(None)) {
                continue;
            }
            self.vm.retire_completed_native(work);
            result?.unwrap().into_action()?;
            return Ok(());
        }
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        assert_eq!(self.references(), 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_snapshots_clear_retires_wide_displaced_table() {
        let width = 4096;
        let mut probe = CollectionSnapshotProbe::new(4, width).unwrap();
        let initial = probe.references();
        probe.perform().unwrap();
        assert_eq!(probe.references(), initial);
        for _ in 0..1024 {
            let before = probe.references();
            let done = probe.advance().unwrap();
            assert!(before - probe.references() <= 64);
            if done {
                break;
            }
        }
        assert_eq!(probe.references(), 1);
        probe.recover().unwrap();
    }

    #[test]
    fn collection_snapshots_duplicate_enum_input_is_released_in_slices() {
        let width = 4096;
        let mut probe = CollectionSnapshotProbe::new(0, width).unwrap();
        let initial = probe.references();
        probe.perform().unwrap();
        assert_eq!(probe.references(), initial + width + 1);
        for _ in 0..1024 {
            let before = probe.references();
            let done = probe.advance().unwrap();
            assert!(before - probe.references() <= 64);
            if done {
                break;
            }
        }
        assert_eq!(probe.references(), initial + 1);
        probe.recover().unwrap();
    }
    #[test]
    fn enum_constructor_holds_no_extra_symbol_column_between_slices() {
        let mut p = CollectionSnapshotProbe::new(7, 4096).unwrap();
        let initial = p.references();
        let mut work = crate::enumerations::Construct::new(&p.vm, &p.args).unwrap();
        let mut calls = 0;
        loop {
            let done = work.advance(&mut p.vm).unwrap().is_some();
            calls += 1;
            assert_eq!(p.references(), initial);
            assert!(calls < 1024);
            if done {
                break;
            }
        }
        assert!(calls >= 3 * 4096 / 64);
        drop(work);
        p.recover().unwrap();
    }
    #[test]
    fn collection_snapshots_every_heap_publication_boundary_preserves_owners() {
        const WIDTH: usize = 129;
        for (kind, stages) in [(0, 2), (1, 1), (2, 3), (3, 1), (7, 1)] {
            for allowed in 0..stages {
                let mut p = CollectionSnapshotProbe::new(kind, WIDTH).unwrap();
                let initial = p.references();
                let live = p.vm.heap.live;
                let limit = p.vm.heap.set_test_object_limit(live + allowed);
                assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Resource);
                assert_eq!(p.vm.heap.live, live + allowed);
                let held = match kind {
                    0 => WIDTH + 1,
                    1 => WIDTH,
                    // %enum-create now traverses the original list in place.
                    7 => 0,
                    2 | 3 => 2 * WIDTH,
                    _ => unreachable!(),
                };
                assert_eq!(p.references(), initial + held);
                let instructions = p.vm.stats.instructions;
                loop {
                    let before = p.references();
                    let done = p.advance().unwrap();
                    assert!(before - p.references() <= 64);
                    assert_eq!(p.vm.stats.instructions, instructions);
                    if done {
                        break;
                    }
                }
                let published = match kind {
                    0 => allowed,
                    2 => allowed * WIDTH,
                    _ => 0,
                };
                assert_eq!(p.references(), initial + published);
                p.vm.heap.set_test_object_limit(limit);
                p.perform().unwrap();
                p.recover().unwrap();
            }
        }
    }

    #[test]
    fn collection_snapshots_invalid_tail_and_stale_updates_retain_partial_data() {
        let mut p = CollectionSnapshotProbe::new(0, 129).unwrap();
        p.args[0] =
            p.vm.list(
                &vec![Value::Symbol(p.marker.clone().into()); 129],
                Value::Boolean(false),
                true,
            )
            .unwrap();
        let count = p.references();
        assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Assertion);
        assert_eq!(p.references(), count + 129);
        p.recover().unwrap();

        let mut p = CollectionSnapshotProbe::new(5, 129).unwrap();
        p.args[1] = p.vm.num(crate::Number::integer(1)).unwrap();
        let count = p.references();
        assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Assertion);
        assert_eq!(p.references(), count + 258);
        p.vm.drain_execution_retirement(None).unwrap();
        assert_eq!(p.references(), count);
        p.args[1] = p.vm.num(crate::Number::integer(0)).unwrap();
        p.perform().unwrap();
        p.recover().unwrap();
    }
}
