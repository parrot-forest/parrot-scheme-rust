use super::{Function, Instructions, Op, RuntimeDatum, reserve_input_nodes};
use crate::{Error, ErrorKind, Result, Vm};
use alloc::{string::String, vec::Vec};
use core::mem::size_of;
use triomphe::Arc;

fn no_space() -> Error {
    Error::try_message(ErrorKind::Resource, "Cannot allocate installed bytecode")
}

fn slots<T>(vm: &Vm, count: usize) -> Result<Vec<T>> {
    let bytes = count.saturating_mul(size_of::<T>());
    crate::runtime_costs::reserve(vm, count as u64, bytes as u64)?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| no_space())?;
    Ok(values)
}

fn copy_text(vm: &Vm, source: &str) -> Result<String> {
    let bytes = source.len() as u64;
    crate::runtime_costs::reserve(vm, bytes.div_ceil(32), bytes)?;
    let mut owned = String::new();
    owned
        .try_reserve_exact(source.len())
        .map_err(|_| no_space())?;
    for chunk in crate::source::scan_chunks(source) {
        vm.charge_work(0)?;
        owned.push_str(chunk);
    }
    Ok(owned)
}

fn copy_slice<T: Clone>(vm: &Vm, source: &[T]) -> Result<Vec<T>> {
    let mut copy = slots(vm, source.len())?;
    for chunk in source.chunks(64) {
        vm.charge_work(0)?;
        copy.extend_from_slice(chunk);
    }
    Ok(copy)
}

impl Function {
    pub(crate) fn copy_for_install(vm: &Vm, functions: &[Self]) -> Result<Vec<Self>> {
        let mut installed = slots(vm, functions.len())?;
        for f in functions {
            let mut params = slots(vm, f.params.len())?;
            for name in &f.params {
                params.push(copy_text(vm, name)?);
            }
            let mut locals = crate::name_table::NameTable::new();
            for (key, value) in f.locals.iter() {
                crate::runtime_costs::reserve(vm, 1, size_of::<(String, String)>() as u64)?;
                locals.try_set(
                    copy_text(vm, key)?,
                    copy_text(vm, value)?,
                    "Cannot copy compiled local name",
                )?;
            }
            installed.push(Self {
                trace_scope: f.trace_scope,
                name: copy_text(vm, &f.name)?,
                params,
                rest: f
                    .rest
                    .as_deref()
                    .map(|name| copy_text(vm, name))
                    .transpose()?,
                param_slots: f.param_slots.clone(),
                locations: copy_slice(vm, &f.locations)?,
                lexical_depths: copy_slice(vm, &f.lexical_depths)?,
                locals,
                code: f.code.clone(),
            });
        }
        Ok(installed)
    }
}

impl Instructions {
    #[cfg(test)]
    pub(crate) fn relocation_slice(&mut self, vm: &Vm) -> Result<&mut [Op]> {
        crate::arithmetic_slice::finish(self.relocation_slice_scheduled(
            vm,
            &mut super::CompileSlice::new(core::num::NonZeroUsize::MAX),
        ))
    }
    pub(crate) async fn relocation_slice_scheduled(
        &mut self,
        vm: &Vm,
        slice: &mut super::CompileSlice,
    ) -> Result<&mut [Op]> {
        let Some(code) = self.0.as_mut() else {
            return Ok(&mut []);
        };
        if Arc::get_mut(code).is_none() {
            let mut copy = slots(vm, code.len())?;
            for op in code.iter() {
                slice.step(&vm.cancellation).await?;
                vm.charge_work(1)?;
                copy.push(match op {
                    Op::Load(name) => Op::Load(copy_text(vm, name)?),
                    Op::Standard(name) => Op::Standard(copy_text(vm, name)?),
                    Op::Declare(name) => Op::Declare(copy_text(vm, name)?),
                    Op::Define(name) => Op::Define(copy_text(vm, name)?),
                    Op::Initialize(name) => Op::Initialize(copy_text(vm, name)?),
                    Op::Set(name) => Op::Set(copy_text(vm, name)?),
                    Op::SyntaxPlan(plan) => {
                        vm.reserve_syntax_plan_copy(plan)?;
                        Op::SyntaxPlan(crate::syntax::syntax_box(plan.try_copy(&vm.cancellation)?)?)
                    }
                    _ => {
                        let operands: &[RuntimeDatum] = match op {
                            Op::Constant(datum) => core::slice::from_ref(datum),
                            Op::CaseMatch(datums) => datums,
                            _ => &[],
                        };
                        if !operands.is_empty() {
                            if let Some(budget) = &vm.heap.budget {
                                reserve_input_nodes(operands.iter(), budget, &vm.cancellation)?;
                            }
                        }
                        op.try_copy(&vm.cancellation)?
                    }
                });
            }
            crate::runtime_costs::reserve(
                vm,
                1,
                (size_of::<Vec<Op>>() + 2 * size_of::<usize>()) as u64,
            )?;
            if crate::runtime_costs::consume_relocated_instructions_arc_failure() {
                return Err(no_space());
            }
            *code = Arc::try_new(copy).map_err(|_| no_space())?;
        }
        Ok(Arc::get_mut(code)
            .expect("private instructions after relocation copy")
            .as_mut_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, ErrorKind, ResourceLimits, resources::ResourceBudget};

    #[test]
    fn wide_install_name_cancels_during_copy_and_retries_with_exact_budget() {
        let mut vm = Vm::default();
        let name = "a".repeat(4095) + "\u{1f642}" + &"b".repeat(8192);
        vm.set_cancellation(Cancellation::after_polls(3).0).unwrap();
        assert_eq!(
            copy_text(&vm, &name).err().map(|e| e.kind),
            Some(ErrorKind::Cancelled)
        );
        vm.set_cancellation(Cancellation::default()).unwrap();
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits::default()).unwrap(),
        ));
        assert_eq!(copy_text(&vm, "").unwrap(), "");
        assert_eq!(copy_text(&vm, &name).unwrap(), name);
        assert_eq!(vm.resources().allocation_bytes, name.len() as u64);
        assert_eq!(vm.resources().work_units, (name.len() as u64).div_ceil(32));
    }

    #[test]
    fn shared_name_operands_remain_intact_when_relocation_is_cancelled() {
        let mut vm = Vm::default();
        let name = "x".repeat(16384);
        let constructors: [fn(String) -> Op; 6] = [
            Op::Load,
            Op::Standard,
            Op::Declare,
            Op::Define,
            Op::Initialize,
            Op::Set,
        ];
        for make_op in constructors {
            let original: Instructions = alloc::vec![make_op(name.clone())].into();
            let mut installed = original.clone();
            vm.set_cancellation(Cancellation::after_polls(5).0).unwrap();
            assert_eq!(
                installed.relocation_slice(&vm).err().map(|e| e.kind),
                Some(ErrorKind::Cancelled)
            );
            assert!(Arc::ptr_eq(
                original.0.as_ref().unwrap(),
                installed.0.as_ref().unwrap()
            ));
            vm.set_cancellation(Cancellation::default()).unwrap();
            let ops = installed.relocation_slice(&vm).unwrap();
            let actual = match &ops[0] {
                Op::Load(n)
                | Op::Standard(n)
                | Op::Declare(n)
                | Op::Define(n)
                | Op::Initialize(n)
                | Op::Set(n) => n,
                _ => panic!("unexpected opcode"),
            };
            assert_eq!(actual, &name);
            assert_eq!(
                core::mem::discriminant(&ops[0]),
                core::mem::discriminant(&original[0])
            );
            ops[0] = Op::Return;
            assert!(!matches!(original[0], Op::Return));
        }
    }
}
