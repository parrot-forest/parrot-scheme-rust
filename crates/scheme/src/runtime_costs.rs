use crate::{Number, Result, Vm};

#[cfg(feature = "test-support")]
static FAIL_NEXT_RELOCATED_INSTRUCTIONS: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "test-support")]
static FAIL_NEXT_SOURCE_EXPANSION: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "test-support")]
static FAIL_NEXT_ROOT_REGISTRY_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "test-support")]
static FAIL_NEXT_REALM_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "test-support")]
static FAIL_NEXT_ENUMERATION_CONTEXT_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "test-support")]
static FAIL_NEXT_NATIVE_DOMAIN_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_REGISTRY_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_REGISTRY_OWNER: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_DEADLINE_TIMER: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_IDENTITY_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_AUTHORITY_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_HOST_ENROLLMENT_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_OWNED_CHANNEL_FACTORY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_WAKE_SIGNAL: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_EXECUTION_PAUSE_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_PENDING_WAKE_SIGNAL: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_EXECUTOR_TASK_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
static FAIL_NEXT_FILESYSTEM_ARC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(all(feature = "std", feature = "test-support"))]
std::thread_local! {
    static FAIL_NEXT_OWNED_CHANNEL_REGISTRY: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_relocated_instructions_arc() {
    FAIL_NEXT_RELOCATED_INSTRUCTIONS.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_relocated_instructions_arc_failure() -> bool {
    FAIL_NEXT_RELOCATED_INSTRUCTIONS.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_source_expansion_arc() {
    FAIL_NEXT_SOURCE_EXPANSION.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_root_registry_arc() {
    FAIL_NEXT_ROOT_REGISTRY_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_realm_arc() {
    FAIL_NEXT_REALM_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_enumeration_context_arc() {
    FAIL_NEXT_ENUMERATION_CONTEXT_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn fail_next_native_domain_arc() {
    FAIL_NEXT_NATIVE_DOMAIN_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_native_domain_arc_failure() -> bool {
    FAIL_NEXT_NATIVE_DOMAIN_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_realm_arc_failure() -> bool {
    FAIL_NEXT_REALM_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_enumeration_context_arc_failure() -> bool {
    FAIL_NEXT_ENUMERATION_CONTEXT_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_registry_arc() {
    FAIL_NEXT_HOST_REGISTRY_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_registry_owner() {
    FAIL_NEXT_HOST_REGISTRY_OWNER.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_deadline_timer() {
    FAIL_NEXT_HOST_DEADLINE_TIMER.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_identity_arc() {
    FAIL_NEXT_HOST_IDENTITY_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_authority_arc() {
    FAIL_NEXT_HOST_AUTHORITY_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_host_enrollment_arc() {
    FAIL_NEXT_HOST_ENROLLMENT_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_owned_channel_factory() {
    FAIL_NEXT_OWNED_CHANNEL_FACTORY.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_owned_channel_registry() {
    FAIL_NEXT_OWNED_CHANNEL_REGISTRY.with(|flag| flag.set(true));
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_wake_signal() {
    FAIL_NEXT_WAKE_SIGNAL.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_execution_pause_arc() {
    FAIL_NEXT_EXECUTION_PAUSE_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_pending_wake_signal() {
    FAIL_NEXT_PENDING_WAKE_SIGNAL.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_executor_task_arc() {
    FAIL_NEXT_EXECUTOR_TASK_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn fail_next_filesystem_arc() {
    FAIL_NEXT_FILESYSTEM_ARC.store(true, core::sync::atomic::Ordering::Release);
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_filesystem_arc_failure() -> bool {
    FAIL_NEXT_FILESYSTEM_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_source_expansion_arc_failure() -> bool {
    FAIL_NEXT_SOURCE_EXPANSION.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(feature = "test-support")]
pub(crate) fn consume_root_registry_arc_failure() -> bool {
    FAIL_NEXT_ROOT_REGISTRY_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(not(feature = "test-support"))]
pub(crate) fn consume_enumeration_context_arc_failure() -> bool {
    false
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_registry_arc_failure() -> bool {
    FAIL_NEXT_HOST_REGISTRY_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_registry_owner_failure() -> bool {
    FAIL_NEXT_HOST_REGISTRY_OWNER.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_deadline_timer_failure() -> bool {
    FAIL_NEXT_HOST_DEADLINE_TIMER.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_identity_arc_failure() -> bool {
    FAIL_NEXT_HOST_IDENTITY_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_authority_arc_failure() -> bool {
    FAIL_NEXT_HOST_AUTHORITY_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_host_enrollment_arc_failure() -> bool {
    FAIL_NEXT_HOST_ENROLLMENT_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_owned_channel_factory_failure() -> bool {
    FAIL_NEXT_OWNED_CHANNEL_FACTORY.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_owned_channel_registry_failure() -> bool {
    FAIL_NEXT_OWNED_CHANNEL_REGISTRY.with(|flag| {
        let previous = flag.get();
        flag.set(false);
        previous
    })
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_wake_signal_failure() -> bool {
    FAIL_NEXT_WAKE_SIGNAL.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_execution_pause_arc_failure() -> bool {
    FAIL_NEXT_EXECUTION_PAUSE_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_pending_wake_signal_failure() -> bool {
    FAIL_NEXT_PENDING_WAKE_SIGNAL.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(all(feature = "std", feature = "test-support"))]
pub(crate) fn consume_executor_task_arc_failure() -> bool {
    FAIL_NEXT_EXECUTOR_TASK_ARC.swap(false, core::sync::atomic::Ordering::AcqRel)
}

#[cfg(not(feature = "test-support"))]
pub(crate) fn consume_relocated_instructions_arc_failure() -> bool {
    false
}

#[cfg(not(feature = "test-support"))]
pub(crate) fn consume_source_expansion_arc_failure() -> bool {
    false
}

#[cfg(not(feature = "test-support"))]
pub(crate) fn consume_root_registry_arc_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_host_registry_arc_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_wake_signal_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_pending_wake_signal_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_executor_task_arc_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_host_registry_owner_failure() -> bool {
    false
}

#[cfg(all(feature = "std", not(feature = "test-support")))]
pub(crate) fn consume_host_deadline_timer_failure() -> bool {
    false
}

pub(crate) fn reserve(vm: &Vm, work: u64, allocation: u64) -> Result<()> {
    vm.charge_work(work)?;
    if let Some(budget) = &vm.heap.budget {
        budget.allocate(allocation)?;
    }
    Ok(())
}
fn bits(n: &Number) -> u64 {
    match n {
        Number::Exact(r) => r.numer().bits().max(r.denom().bits()),
        Number::Complex(parts) => bits(&parts.0).max(bits(&parts.1)),
        Number::Inexact(_) => 0,
    }
}
pub(crate) fn integer_bits(
    bits: u64,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: Option<&crate::Cancellation>,
) -> Result<()> {
    if let Some(token) = cancellation {
        token.check()?;
    }
    let words = 1 + bits / 32;
    if let Some(budget) = budget {
        budget.work(4u64.saturating_mul(words).saturating_mul(words))?;
        budget.allocate(if words <= 2 {
            32
        } else {
            256u64.saturating_add(128u64.saturating_mul(words))
        })?;
    }
    Ok(())
}
pub(crate) fn integers<T>(
    vm: &Vm,
    operands: &[&Number],
    operation: impl FnOnce() -> Result<T>,
) -> Result<T> {
    integer_workspace(vm, operands.iter().map(|n| bits(n)).max().unwrap_or(0))?;
    operation()
}
pub(crate) fn rationals<T>(
    vm: &Vm,
    operands: &[&num_rational::BigRational],
    operation: impl FnOnce() -> Result<T>,
) -> Result<T> {
    integer_workspace(
        vm,
        operands
            .iter()
            .map(|n| n.numer().bits().max(n.denom().bits()))
            .max()
            .unwrap_or(0),
    )?;
    operation()
}
pub(crate) fn bigints<T>(
    vm: &Vm,
    operands: &[&num_bigint::BigInt],
    operation: impl FnOnce() -> Result<T>,
) -> Result<T> {
    integer_workspace(vm, operands.iter().map(|n| n.bits()).max().unwrap_or(0))?;
    operation()
}
pub(crate) fn compare(
    vm: &Vm,
    left: &Number,
    right: &Number,
) -> Result<Option<core::cmp::Ordering>> {
    let mixed = matches!((left, right), (Number::Exact(_), Number::Inexact(n)) | (Number::Inexact(n), Number::Exact(_)) if n.is_finite());
    // A finite binary64 value may need a 1075-bit denominator when compared exactly.
    integer_workspace(
        vm,
        bits(left)
            .max(bits(right))
            .max(if mixed { 1075 } else { 0 }),
    )?;
    Ok(left.compare(right))
}
pub(crate) fn numeric_equal(vm: &Vm, left: &Number, right: &Number) -> Result<bool> {
    if let (Number::Complex(a), Number::Complex(b)) = (left, right) {
        return Ok(numeric_equal(vm, &a.0, &b.0)? && numeric_equal(vm, &a.1, &b.1)?);
    }
    if let Number::Complex(parts) = left {
        return Ok(numeric_equal(vm, &parts.0, right)?
            && numeric_equal(vm, &parts.1, &Number::integer(0))?);
    }
    if let Number::Complex(_) = right {
        return numeric_equal(vm, right, left);
    }
    Ok(compare(vm, left, right)? == Some(core::cmp::Ordering::Equal))
}
pub(crate) fn copy_number(vm: &Vm, number: &Number) -> Result<Number> {
    let bytes = number.bytes() as u64;
    reserve(
        vm,
        1 + bytes.div_ceil(4),
        32u64.saturating_add(bytes.saturating_mul(2)),
    )?;
    number.try_copy()
}
pub(crate) fn equivalent(vm: &Vm, left: &Number, right: &Number) -> Result<bool> {
    vm.charge_work(1)?;
    Ok(match (left, right) {
        (Number::Exact(a), Number::Exact(b)) => {
            let words = a
                .numer()
                .bits()
                .saturating_add(a.denom().bits())
                .saturating_add(b.numer().bits())
                .saturating_add(b.denom().bits())
                .div_ceil(32);
            vm.charge_work(words)?;
            a == b
        }
        (Number::Complex(a), Number::Complex(b)) => {
            equivalent(vm, &a.0, &b.0)? && equivalent(vm, &a.1, &b.1)?
        }
        _ => left.equivalent(right),
    })
}
fn integer_workspace(vm: &Vm, bits: u64) -> Result<()> {
    let words = 1 + bits / 32;
    let work = 4u64.saturating_mul(words).saturating_mul(words);
    let allocation = if words <= 2 {
        32
    } else {
        256u64.saturating_add(128u64.saturating_mul(words))
    };
    reserve(vm, work, allocation)
}
pub(crate) fn unicode<T>(
    vm: &Vm,
    scalars: usize,
    normalization: bool,
    operation: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let count = scalars as u64;
    reserve(
        vm,
        1u64.saturating_add(count.saturating_mul(if normalization { 64 } else { 8 })),
        256u64.saturating_add(count.saturating_mul(if normalization { 256 } else { 64 })),
    )?;
    operation()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, ResourceLimits, resources::ResourceBudget};
    fn machine(allocation: u64, work: u64) -> Vm {
        let mut vm = Vm::default();
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: allocation,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        ));
        vm
    }
    #[test]
    fn integer_workspace_is_reserved_before_entering_arithmetic() {
        let n = Number::Exact(num_rational::BigRational::from_integer(
            (num_bigint::BigInt::from(1u8) << 10000) - 1,
        ));
        for (allocation, work, domain) in [(2000, 1_000_000, "Allocation"), (32 << 20, 100, "Work")]
        {
            let vm = machine(allocation, work);
            let mut calls = 0;
            let error = integers(&vm, &[&n, &n], || {
                calls += 1;
                n.calculate(&n, '*', u64::MAX)
            })
            .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert!(error.message.contains(domain), "{error:?}");
            assert_eq!(calls, 0);
        }
    }
    #[test]
    fn unicode_workspace_is_reserved_before_entering_the_operation() {
        let vm = machine(2000, 1_000_000);
        let mut calls = 0;
        let error = unicode(&vm, 100, false, || {
            calls += 1;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        assert_eq!(calls, 0);
    }
}
