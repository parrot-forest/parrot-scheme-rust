use crate::{
    Datum, Error, ErrorKind, Evaluation, Result, RunState, Vm,
    heap::{Object, Value},
};
use alloc::vec::Vec;
use core::fmt;
use spin::Mutex;
use triomphe::Arc as SharedArc;

/// 持有此句柄期间对象会被 GC 保留。句柄只可交回创建它的 VM。
pub struct Root {
    owner: SharedArc<Mutex<Registry>>,
    slot: usize,
}
impl Clone for Root {
    fn clone(&self) -> Self {
        let mut registry = self.owner.lock();
        let Slot::Live { references, .. } = &mut registry.slots[self.slot] else {
            unreachable!("Root slot is not live");
        };
        assert!(
            *references < isize::MAX as usize,
            "Root clone count overflow"
        );
        *references += 1;
        Self {
            owner: self.owner.clone(),
            slot: self.slot,
        }
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let mut registry = self.owner.lock();
        let Slot::Live { references, .. } = &mut registry.slots[self.slot] else {
            unreachable!("Root slot is not live");
        };
        *references -= 1;
        if *references == 0 {
            registry.slots[self.slot] = Slot::Free {
                next: registry.free,
            };
            registry.free = Some(self.slot);
            registry.live -= 1;
        }
    }
}
impl PartialEq for Root {
    fn eq(&self, other: &Self) -> bool {
        if !SharedArc::ptr_eq(&self.owner, &other.owner) {
            return false;
        }
        let registry = self.owner.lock();
        registry.value(self.slot) == registry.value(other.slot)
    }
}
impl fmt::Debug for Root {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Root { .. }")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    HostReference,
    Unspecified,
    Null,
    Boolean,
    Character,
    Symbol,
    Number,
    String,
    Pair,
    Vector,
    Bytevector,
    Procedure,
    Port,
    Eof,
    Record,
    RecordType,
    Condition,
    Hashtable,
    Environment,
    Syntax,
    Other,
}

#[derive(Default)]
pub(crate) struct Roots {
    owner: SharedArc<Mutex<Registry>>,
}

enum Slot {
    Live { value: Value, references: usize },
    Free { next: Option<usize> },
}

#[derive(Default)]
struct Registry {
    slots: Vec<Slot>,
    free: Option<usize>,
    live: usize,
    publication: u64,
}

/// Owned traversal position: no registry lock or VM borrow survives a slice.
pub(crate) struct RootCursor {
    owner: SharedArc<Mutex<Registry>>,
    publication: u64,
    next: usize,
    end: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RootTraceStep {
    Pending,
    Complete,
    Invalidated,
}
impl Registry {
    fn value(&self, slot: usize) -> &Value {
        match &self.slots[slot] {
            Slot::Live { value, .. } => value,
            Slot::Free { .. } => unreachable!("Root slot is not live"),
        }
    }
}
impl Roots {
    /// 创建根注册表并把共享控制块的分配错误返回给 VM 启动方。
    pub(crate) fn try_new() -> Result<Self> {
        if crate::runtime_costs::consume_root_registry_arc_failure() {
            return Err(Error::allocation_failed(
                "Host root registry allocation failed",
            ));
        }
        SharedArc::try_new(Mutex::new(Registry::default()))
            .map(|owner| Self { owner })
            .map_err(|_| Error::allocation_failed("Host root registry allocation failed"))
    }

    pub(crate) fn identity(&self) -> usize {
        SharedArc::as_ptr(&self.owner) as usize
    }
    pub(crate) fn reserve(&mut self, additional: usize) -> Result<()> {
        let mut registry = self.owner.lock();
        let retired = registry.slots.len() - registry.live;
        registry
            .slots
            .try_reserve(additional.saturating_sub(retired))
            .map_err(|_| Error::allocation_failed("Host root registry allocation failed"))?;
        // Importers reserve their root before making a heap object observable.
        // A full publication counter must reject at the same boundary as storage.
        registry
            .publication
            .checked_add(additional as u64)
            .ok_or_else(|| {
                Error::try_message(
                    ErrorKind::Resource,
                    "Host root publication identity exhausted",
                )
            })?;
        Ok(())
    }
    pub(crate) fn keep(&mut self, value: Value) -> Result<Root> {
        self.reserve(1)?;
        let mut registry = self.owner.lock();
        // Only this VM publishes. Root handles on other threads only release or clone.
        let publication = registry.publication + 1;
        let entry = Slot::Live {
            value,
            references: 1,
        };
        // A slot is reused only after its last handle is dropped under this lock.
        let slot = if let Some(slot) = registry.free {
            let Slot::Free { next } = registry.slots[slot] else {
                unreachable!("Root free list contains a live slot");
            };
            registry.free = next;
            registry.slots[slot] = entry;
            slot
        } else {
            let slot = registry.slots.len();
            registry.slots.push(entry);
            slot
        };
        registry.live += 1;
        registry.publication = publication;
        Ok(Root {
            owner: self.owner.clone(),
            slot,
        })
    }
    pub(crate) fn keep_condition(&mut self, value: Value) -> Result<alloc::boxed::Box<Root>> {
        let root = self.keep(value)?;
        <alloc::boxed::Box<Root> as fallible_collections::FallibleBox<Root>>::try_new(root)
            .map_err(|_| Error::allocation_failed("Condition root storage allocation failed"))
    }
    pub(crate) fn get(&self, root: &Root) -> Result<Value> {
        if !SharedArc::ptr_eq(&self.owner, &root.owner) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Value belongs to another VM",
            ));
        }
        Ok(self.owner.lock().value(root.slot).clone())
    }
    pub(crate) fn get_many(&self, roots: &[Root]) -> Result<Vec<Value>> {
        let mut values = Vec::new();
        values
            .try_reserve_exact(roots.len())
            .map_err(|_| Error::allocation_failed("Host value list allocation failed"))?;
        for root in roots {
            values.push(self.get(root)?);
        }
        Ok(values)
    }
    pub(crate) fn keep_many<I>(&mut self, values: I) -> Result<Vec<Root>>
    where
        I: IntoIterator<Item = Value>,
        I::IntoIter: ExactSizeIterator,
    {
        // A borrowed/cloned iterator lets an invocation retain its source on
        // root admission failure, without allocating a second input vector.
        let values = values.into_iter();
        let mut roots = Vec::new();
        roots
            .try_reserve_exact(values.len())
            .map_err(|_| Error::allocation_failed("Host handle list allocation failed"))?;
        self.reserve(values.len())?;
        for value in values {
            roots.push(self.keep(value)?);
        }
        Ok(roots)
    }
    #[cfg(test)]
    pub(crate) fn trace(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        let mut cursor = self.trace_cursor();
        loop {
            match self.trace_step(&mut cursor, out, 64, cancellation)? {
                RootTraceStep::Complete => return Ok(()),
                RootTraceStep::Pending => {}
                RootTraceStep::Invalidated => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Host root trace was invalidated",
                    ));
                }
            }
        }
    }

    pub(crate) fn trace_valid(&self, cursor: &RootCursor) -> bool {
        let registry = self.owner.lock();
        SharedArc::ptr_eq(&cursor.owner, &self.owner) && cursor.publication == registry.publication
    }
    pub(crate) fn trace_cursor(&self) -> RootCursor {
        let registry = self.owner.lock();
        RootCursor {
            owner: self.owner.clone(),
            publication: registry.publication,
            next: 0,
            end: registry.slots.len(),
        }
    }

    /// The limit counts slots, including retired holes. Publication invalidates
    /// the whole trace, including reuse of a slot already visited. Drops and
    /// clones cannot add a reachable value, so they need no restart.
    pub(crate) fn trace_step(
        &self,
        cursor: &mut RootCursor,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        limit: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<RootTraceStep> {
        let registry = self.owner.lock();
        if !SharedArc::ptr_eq(&cursor.owner, &self.owner)
            || cursor.publication != registry.publication
        {
            return Ok(RootTraceStep::Invalidated);
        }
        if cursor.next == cursor.end {
            return Ok(RootTraceStep::Complete);
        }
        if let Some(token) = cancellation {
            token.check()?;
        }
        let end = cursor.next.saturating_add(limit.min(64)).min(cursor.end);
        for slot in &registry.slots[cursor.next..end] {
            if let Slot::Live { value, .. } = slot {
                out.push(value.clone());
            }
        }
        cursor.next = end;
        Ok(if end == cursor.end {
            RootTraceStep::Complete
        } else {
            RootTraceStep::Pending
        })
    }
}

impl Vm {
    pub fn import_value(&mut self, datum: &Datum, mutable: bool) -> Result<Root> {
        self.roots.reserve(1)?;
        let value = self.import(datum, mutable, 0)?;
        self.roots.keep(value)
    }
    pub fn export_value(&self, root: &Root) -> Result<Datum> {
        self.export(&self.roots.get(root)?)
    }
    pub fn value_kind(&self, root: &Root) -> Result<ValueKind> {
        self.kind_of_value(&self.roots.get(root)?)
    }
    pub(crate) fn kind_of_value(&self, value: &Value) -> Result<ValueKind> {
        Ok(match value {
            Value::Unspecified => ValueKind::Unspecified,
            Value::Nil => ValueKind::Null,
            Value::Boolean(_) => ValueKind::Boolean,
            Value::Character(_) => ValueKind::Character,
            Value::Symbol(_) => ValueKind::Symbol,
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => ValueKind::Procedure,
            value => match self.heap.get(value)? {
                Object::HostReference(_) => ValueKind::HostReference,
                Object::Number(_) => ValueKind::Number,
                Object::String(..) => ValueKind::String,
                Object::Pair(..) | Object::PagedPair => ValueKind::Pair,
                Object::Vector(..) => ValueKind::Vector,
                Object::Bytevector(..) => ValueKind::Bytevector,
                Object::Closure { .. }
                | Object::CaseClosure(_)
                | Object::Continuation(_)
                | Object::Native(_) => ValueKind::Procedure,
                Object::Port(_) => ValueKind::Port,
                Object::Eof => ValueKind::Eof,
                Object::Record(..) => ValueKind::Record,
                Object::RecordType(_) => ValueKind::RecordType,
                Object::Condition(_) => ValueKind::Condition,
                Object::Hashtable(_) => ValueKind::Hashtable,
                Object::EvaluationEnvironment(_) => ValueKind::Environment,
                Object::Syntax(_) => ValueKind::Syntax,
                _ => ValueKind::Other,
            },
        })
    }
    /// 可变性是容器本身的属性，不沿对象图递归。
    pub fn value_is_mutable(&self, root: &Root) -> Result<bool> {
        match self.heap.get(&self.roots.get(root)?)? {
            Object::PagedPair => Ok(true),
            Object::Pair(_, _, mutable)
            | Object::String(_, mutable)
            | Object::Vector(_, mutable)
            | Object::Bytevector(_, mutable) => Ok(*mutable),
            _ => Err(Error::try_message(
                ErrorKind::Type,
                "Expected mutable-capable container",
            )),
        }
    }
    pub fn value_eqv(&self, a: &Root, b: &Root) -> Result<bool> {
        crate::primitives::eqv(self, &self.roots.get(a)?, &self.roots.get(b)?)
    }
    pub fn pair_car(&mut self, root: &Root) -> Result<Root> {
        let value = self.roots.get(root)?;
        self.heap.get(&value)?;
        let Some((car, _, _)) = self.heap.pair_fields(&value) else {
            return Err(Error::try_message(ErrorKind::Type, "Expected pair"));
        };
        self.roots.keep(car.clone())
    }
    pub fn pair_cdr(&mut self, root: &Root) -> Result<Root> {
        let value = self.roots.get(root)?;
        self.heap.get(&value)?;
        let Some((_, cdr, _)) = self.heap.pair_fields(&value) else {
            return Err(Error::try_message(ErrorKind::Type, "Expected pair"));
        };
        self.roots.keep(cdr)
    }
    pub fn vector_ref(&mut self, root: &Root, index: usize) -> Result<Root> {
        let value = self.roots.get(root)?;
        let Object::Vector(values, _) = self.heap.get(&value)? else {
            return Err(Error::try_message(ErrorKind::Type, "Expected vector"));
        };
        let value = values
            .get(index)
            .ok_or_else(|| Error::try_message(ErrorKind::Range, "Vector index out of bounds"))?
            .clone();
        self.roots.keep(value)
    }
    pub fn set_pair_car(&mut self, root: &Root, value: &Root) -> Result<()> {
        self.set_pair_field(root, value, true)
    }
    pub fn set_pair_cdr(&mut self, root: &Root, value: &Root) -> Result<()> {
        self.set_pair_field(root, value, false)
    }
    fn set_pair_field(&mut self, root: &Root, value: &Root, car: bool) -> Result<()> {
        let target = self.roots.get(root)?;
        let value = self.roots.get(value)?;
        self.heap.get(&target)?;
        let Some((a, b, mutable)) = self.heap.pair_fields(&target) else {
            return Err(Error::try_message(ErrorKind::Type, "Expected pair"));
        };
        if !mutable {
            return Err(Error::try_message(ErrorKind::Assertion, "Immutable pair"));
        }
        let changed_cdr = !car && b != value;
        let updated = if car {
            Object::Pair(value, b, true)
        } else {
            Object::Pair(a.clone(), value, true)
        };
        self.heap.replace(&target, updated)?;
        use crate::native_work::PendingWork;
        match &mut self.native_work {
            Some(PendingWork::ListShape(walk)) if changed_cdr => walk.restart_after_cdr_write(),
            Some(PendingWork::ListConversion(walk)) if changed_cdr => {
                walk.restart_after_cdr_write()
            }
            Some(PendingWork::ListCopy(work)) if car || changed_cdr => work.restart(),
            Some(PendingWork::ListAppend(work)) if car || changed_cdr => work.restart(),
            Some(PendingWork::ListApply(work)) if car || changed_cdr => work.restart(),
            Some(PendingWork::Record(work)) if car || changed_cdr => work.restart(),
            Some(PendingWork::IntegerListBytes(work)) if car || changed_cdr => work.restart(),
            _ => {}
        }
        Ok(())
    }
    pub fn set_vector_ref(&mut self, root: &Root, index: usize, value: &Root) -> Result<()> {
        let target = self.roots.get(root)?;
        let value = self.roots.get(value)?;
        self.heap.set_vector_element(&target, index, value)?;
        if let Some(crate::native_work::PendingWork::Record(work)) = &mut self.native_work {
            work.restart_vector(&target);
        }
        Ok(())
    }
    /// 标准外部表示拒绝循环数据；调试预览不参与此接口。
    pub fn write_value(&self, root: &Root) -> Result<alloc::string::String> {
        let value = self.roots.get(root)?;
        self.check_writer_graph(&value)?;
        self.render(&value, false)
    }
    /// 调用已保活的过程，不通过源码插值或全局临时绑定传递参数。
    pub fn call_value(&mut self, procedure: &Root, arguments: &[Root]) -> Result<Evaluation> {
        let procedure = self.roots.get(procedure)?;
        let arguments = self.roots.get_many(arguments)?;
        self.start_call(procedure, arguments)?;
        loop {
            match self.run_slice(4096)? {
                RunState::Complete(result) => return Ok(result),
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => self.wait_for_host(),
                RunState::Yielded => {}
            }
        }
    }
}

#[cfg(feature = "test-support")]
pub fn prepare_host_reference_publication(vm: &mut Vm) -> Result<Vec<Root>> {
    let available = {
        let registry = vm.roots.owner.lock();
        registry.slots.capacity() - registry.live
    };
    let mut held = Vec::new();
    held.try_reserve_exact(available)
        .map_err(|_| Error::allocation_failed("Probe root preparation failed"))?;
    for _ in 0..available {
        held.push(vm.roots.keep(Value::Boolean(true))?);
    }
    vm.heap.prepare_vector_allocation_probe()?;
    Ok(held)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "std")]
    use alloc::sync::Arc;

    #[test]
    fn port_objects_reference_refusal_releases_only_the_last_owner() {
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};
        struct Payload(Arc<AtomicUsize>);
        impl Drop for Payload {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let ty = crate::HostType::<Payload>::new("reference-drop").unwrap();
        for exhausted_identity in [false, true] {
            for shared in [false, true] {
                let drops = Arc::new(AtomicUsize::new(0));
                let mut vm = Vm::default();
                let payload = ty.wrap(Payload(drops.clone())).unwrap();
                let other = shared.then(|| payload.clone());
                let old = vm.heap.live;
                let limit = vm.heap.set_test_object_limit(if exhausted_identity {
                    usize::MAX
                } else {
                    old
                });
                let generation = vm.roots.owner.lock().publication;
                if exhausted_identity {
                    vm.roots.owner.lock().publication = u64::MAX;
                }
                assert_eq!(
                    vm.import_reference(payload).unwrap_err().kind,
                    ErrorKind::Resource
                );
                assert_eq!(vm.heap.live, old, "failed reference became a heap object");
                assert_eq!(drops.load(Ordering::SeqCst), usize::from(!shared));
                vm.roots.owner.lock().publication = generation;
                vm.heap.set_test_object_limit(limit);
                if let Some(other) = other {
                    let root = vm.import_reference(other).unwrap();
                    let exported = vm.export_reference(&root).unwrap();
                    drop(root);
                    vm.try_collect_garbage().unwrap();
                    assert_eq!(drops.load(Ordering::SeqCst), 0);
                    drop(exported);
                }
                drop(vm);
                assert_eq!(drops.load(Ordering::SeqCst), 1);
            }
        }
    }

    #[test]
    fn sliced_root_scan_bounds_sparse_slots_and_resumes_without_duplicates() {
        let mut roots = Roots::default();
        let mut handles: Vec<_> = (0..257)
            .map(|id| Some(roots.keep(Value::Object(id)).unwrap()))
            .collect();
        for (id, handle) in handles.iter_mut().enumerate() {
            if id % 3 != 0 {
                drop(handle.take());
            }
        }
        let mut cursor = roots.trace_cursor();
        let mut seen = Vec::new();
        assert_eq!(
            roots.trace_step(&mut cursor, &mut seen, 0, None).unwrap(),
            RootTraceStep::Pending
        );
        assert_eq!(cursor.next, 0);
        loop {
            let old = cursor.next;
            let step = roots.trace_step(&mut cursor, &mut seen, 7, None).unwrap();
            assert!(cursor.next - old <= 7);
            assert!(roots.owner.try_lock().is_some());
            if step == RootTraceStep::Complete {
                break;
            }
            assert_eq!(step, RootTraceStep::Pending);
        }
        assert_eq!(cursor.next, 257);
        assert_eq!(
            seen,
            (0..257).step_by(3).map(Value::Object).collect::<Vec<_>>()
        );
        let before = seen.len();
        assert_eq!(
            roots.trace_step(&mut cursor, &mut seen, 64, None).unwrap(),
            RootTraceStep::Complete
        );
        assert_eq!(seen.len(), before);
    }

    #[test]
    fn root_publication_invalidates_both_append_and_already_scanned_slot_reuse() {
        for reuse in [false, true] {
            let mut roots = Roots::default();
            let first = roots.keep(Value::Boolean(true)).unwrap();
            let held = roots.keep(Value::Nil).unwrap();
            let mut cursor = roots.trace_cursor();
            let mut seen = Vec::new();
            assert_eq!(
                roots.trace_step(&mut cursor, &mut seen, 1, None).unwrap(),
                RootTraceStep::Pending
            );
            if reuse {
                drop(first);
            }
            let new = roots.keep(Value::Boolean(false)).unwrap();
            assert_eq!(new.slot, if reuse { 0 } else { 2 });
            assert_eq!(
                roots.trace_step(&mut cursor, &mut seen, 64, None).unwrap(),
                RootTraceStep::Invalidated
            );
            assert_eq!(seen, [Value::Boolean(true)]);
            seen.clear();
            roots.trace(&mut seen, None).unwrap();
            assert!(seen.contains(&Value::Boolean(false)));
            assert_eq!(roots.get(&held).unwrap(), Value::Nil);
        }
    }

    #[test]
    fn root_clone_and_retirement_between_slices_keep_surviving_handles_visible() {
        let mut roots = Roots::default();
        let first = roots.keep(Value::Boolean(true)).unwrap();
        let second = roots.keep(Value::Boolean(false)).unwrap();
        let retired = roots.keep(Value::Nil).unwrap();
        let mut cursor = roots.trace_cursor();
        let mut seen = Vec::new();
        roots.trace_step(&mut cursor, &mut seen, 1, None).unwrap();
        let survivor = second.clone();
        drop(second);
        drop(first);
        drop(retired);
        assert_eq!(
            roots.trace_step(&mut cursor, &mut seen, 64, None).unwrap(),
            RootTraceStep::Complete
        );
        assert_eq!(seen, [Value::Boolean(true), Value::Boolean(false)]);
        assert_eq!(roots.get(&survivor).unwrap(), Value::Boolean(false));
    }

    #[test]
    fn root_cursor_rejects_foreign_registry_and_publishes_no_values_after_cancel() {
        let mut roots = Roots::default();
        let handles: Vec<_> = (0..129).map(|_| roots.keep(Value::Nil).unwrap()).collect();
        let mut cursor = roots.trace_cursor();
        let mut seen = Vec::new();
        assert_eq!(
            Roots::default()
                .trace_step(&mut cursor, &mut seen, 64, None)
                .unwrap(),
            RootTraceStep::Invalidated
        );
        let token = crate::Cancellation::default();
        token.cancel();
        assert_eq!(
            roots
                .trace_step(&mut cursor, &mut seen, 64, Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(cursor.next, 0);
        assert!(seen.is_empty());
        assert_eq!(
            roots
                .trace_step(&mut cursor, &mut seen, usize::MAX, None)
                .unwrap(),
            RootTraceStep::Pending
        );
        assert_eq!(cursor.next, 64);
        assert_eq!(seen.len(), 64);
        drop(handles);
    }

    #[test]
    fn exhausted_root_publication_identity_does_not_reuse_a_slot_or_wrap() {
        let mut roots = Roots::default();
        let held = roots.keep(Value::Boolean(true)).unwrap();
        let retired = roots.keep(Value::Nil).unwrap();
        let slot = retired.slot;
        drop(retired);
        roots.owner.lock().publication = u64::MAX;
        let mut cursor = roots.trace_cursor();
        assert_eq!(
            roots.keep(Value::Boolean(false)).unwrap_err().kind,
            ErrorKind::Resource
        );
        let registry = roots.owner.lock();
        assert_eq!(registry.publication, u64::MAX);
        assert_eq!(registry.live, 1);
        assert_eq!(registry.free, Some(slot));
        drop(registry);
        let mut seen = Vec::new();
        assert_eq!(
            roots.trace_step(&mut cursor, &mut seen, 64, None).unwrap(),
            RootTraceStep::Complete
        );
        assert_eq!(seen, [Value::Boolean(true)]);
        assert_eq!(roots.get(&held).unwrap(), Value::Boolean(true));
    }

    #[test]
    fn uncaught_conditions_hold_one_registry_slot_until_the_last_handle_drops() {
        let mut vm = Vm::default();
        vm.eval("(define retained 'old)").unwrap();
        let baseline = vm.roots.owner.lock().live;
        for value in ["#t", "(lambda () #t)", "(make-message-condition \"λ🙂\")"] {
            let failure = vm
                .eval(&alloc::format!("(set! retained (raise {value}))"))
                .unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Uncaught);
            assert_eq!(vm.roots.owner.lock().live, baseline + 1);
            let handle = failure.condition.as_deref().unwrap().clone();
            drop(failure);
            vm.try_collect_garbage().unwrap();
            assert!(vm.value_kind(&handle).is_ok());
            assert_eq!(vm.roots.owner.lock().live, baseline + 1);
            drop(handle);
            assert_eq!(vm.roots.owner.lock().live, baseline);
            assert_eq!(vm.eval("retained").unwrap().values, ["old"]);
        }
    }

    #[test]
    fn sparse_root_retirement_amortizes_full_registry_scans() {
        let mut roots = Roots::default();
        roots.reserve(1024).unwrap();
        let initial = roots.owner.lock().slots.capacity();
        let held = (1..initial)
            .map(|_| roots.keep(Value::Boolean(true)).unwrap())
            .collect::<Vec<_>>();
        let iterations = initial * 4;
        for _ in 0..iterations {
            drop(roots.keep(Value::Boolean(false)).unwrap());
        }
        assert_eq!(roots.owner.lock().slots.capacity(), initial);
        assert_eq!(roots.owner.lock().slots.len(), initial);
        assert_eq!(roots.owner.lock().live, held.len());
        assert!(
            held.iter()
                .all(|root| roots.get(root).unwrap() == Value::Boolean(true))
        );
        let mut traced = Vec::new();
        roots.trace(&mut traced, None).unwrap();
        assert_eq!(traced.len(), held.len());
        assert!(traced.iter().all(|value| *value == Value::Boolean(true)));
        drop(held);
        roots.trace(&mut Vec::new(), None).unwrap();
        assert_eq!(roots.owner.lock().live, 0);
    }

    #[test]
    fn released_roots_reuse_registry_capacity_without_collection() {
        let mut roots = Roots::default();
        let survivor = roots.keep(Value::Boolean(true)).unwrap();
        let clone = survivor.clone();
        let capacity = roots.owner.lock().slots.capacity();
        for _ in 0..65_536 {
            let transient = roots.keep(Value::Boolean(false)).unwrap();
            assert_eq!(roots.get(&transient).unwrap(), Value::Boolean(false));
            drop(transient);
            assert!(
                roots.owner.lock().slots.capacity() <= capacity,
                "retired registrations grew from {capacity} to {} slots",
                roots.owner.lock().slots.capacity()
            );
        }
        drop(survivor);
        let mut traced = Vec::new();
        roots.trace(&mut traced, None).unwrap();
        assert_eq!(traced, [Value::Boolean(true)]);
        assert_eq!(roots.get(&clone).unwrap(), Value::Boolean(true));
        drop(clone);
        roots.trace(&mut Vec::new(), None).unwrap();
        assert_eq!(roots.owner.lock().live, 0);
    }

    #[test]
    fn root_batch_reservation_reclaims_retired_entries_before_growth() {
        let mut roots = Roots::default();
        roots.reserve(32).unwrap();
        let capacity = roots.owner.lock().slots.capacity();
        let mut held = (0..capacity)
            .map(|_| roots.keep(Value::Nil).unwrap())
            .collect::<Vec<_>>();
        let survivor = held.pop().unwrap();
        drop(held);
        roots.reserve(capacity - 1).unwrap();
        assert_eq!(roots.owner.lock().slots.capacity(), capacity);
        assert_eq!(roots.owner.lock().live, 1);
        let held = (1..capacity)
            .map(|_| roots.keep(Value::Boolean(false)).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(roots.owner.lock().slots.capacity(), capacity);
        let failure = roots.reserve(usize::MAX).unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert_eq!(roots.owner.lock().live, capacity);
        assert_eq!(roots.get(&survivor).unwrap(), Value::Nil);
        assert!(held.iter().all(|root| roots.get(root).is_ok()));
    }

    #[test]
    fn failed_root_registry_reservation_keeps_handles_and_tracing_intact() {
        let mut roots = Roots::default();
        let first = roots.keep(Value::Boolean(true)).unwrap();
        let retired = roots.keep(Value::Nil).unwrap();
        drop(retired);
        let before = {
            let registry = roots.owner.lock();
            (
                registry.slots.len(),
                registry.slots.capacity(),
                registry.live,
                registry.free,
            )
        };
        let failure = roots.reserve(usize::MAX).unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert_eq!(failure.message, "Host root registry allocation failed");
        {
            let registry = roots.owner.lock();
            assert_eq!(
                (
                    registry.slots.len(),
                    registry.slots.capacity(),
                    registry.live,
                    registry.free
                ),
                before
            );
        }
        assert_eq!(roots.get(&first).unwrap(), Value::Boolean(true));
        let next = roots.keep(Value::Boolean(false)).unwrap();
        let mut traced = Vec::new();
        roots.trace(&mut traced, None).unwrap();
        assert_eq!(traced, [Value::Boolean(true), Value::Boolean(false)]);
        assert_eq!(roots.owner.lock().live, 2);
        assert_eq!(
            Roots::default().get(&first).unwrap_err().kind,
            ErrorKind::State
        );
        drop(first);
        drop(next);
        traced.clear();
        roots.trace(&mut traced, None).unwrap();
        assert!(traced.is_empty());
        assert_eq!(roots.owner.lock().live, 0);
    }

    #[test]
    fn interrupted_root_snapshot_releases_registry_and_retries_all_slots() {
        let mut roots = Roots::default();
        let handles: Vec<_> = (0..193).map(|_| roots.keep(Value::Nil).unwrap()).collect();
        let token = crate::Cancellation::after_polls(2).0;
        let mut seen = Vec::new();
        assert_eq!(
            roots.trace(&mut seen, Some(&token)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(seen.len(), 64);
        assert_eq!(roots.get(handles.last().unwrap()).unwrap(), Value::Nil);
        seen.clear();
        roots.trace(&mut seen, None).unwrap();
        assert_eq!(seen.len(), handles.len());
    }

    #[test]
    fn cloned_roots_delay_slot_reuse_and_compare_values_with_one_lock() {
        let mut roots = Roots::default();
        let first = roots.keep(Value::Boolean(true)).unwrap();
        let clone = first.clone();
        let slot = first.slot;
        drop(first);
        let other = roots.keep(Value::Boolean(true)).unwrap();
        assert_ne!(other.slot, slot);
        assert_eq!(clone, other);
        assert_eq!(clone, clone);
        assert_ne!(clone, Roots::default().keep(Value::Boolean(true)).unwrap());
        drop(clone);
        let replacement = roots.keep(Value::Boolean(false)).unwrap();
        assert_eq!(replacement.slot, slot);
        assert_ne!(replacement, other);
        assert_eq!(roots.get(&other).unwrap(), Value::Boolean(true));
    }

    #[test]
    fn root_handles_outlive_their_vm_without_holding_its_heap() {
        let root = Roots::default().keep(Value::Nil).unwrap();
        let clone = root.clone();
        assert_eq!(root, clone);
        drop(root);
        assert_eq!(clone, clone.clone());
    }

    #[cfg(feature = "std")]
    #[test]
    fn root_clones_and_last_drops_race_with_gc_and_slot_reuse() {
        let mut vm = Vm::default();
        let pair = vm
            .import_value(&Datum::list(alloc::vec![Datum::Boolean(true)]), true)
            .unwrap();
        let worker = pair.clone();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let worker_barrier = barrier.clone();
        let thread = std::thread::spawn(move || {
            worker_barrier.wait();
            for _ in 0..20_000 {
                let first = worker.clone();
                let second = first.clone();
                assert_eq!(first, second);
                drop((first, second));
            }
            drop(worker);
        });
        barrier.wait();
        for _ in 0..256 {
            let transient = vm.import_value(&Datum::Boolean(false), false).unwrap();
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.export_value(&transient).unwrap(), Datum::Boolean(false));
            assert_eq!(vm.write_value(&pair).unwrap(), "(#t)");
            drop(transient);
        }
        thread.join().unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.write_value(&pair).unwrap(), "(#t)");
        drop(pair);
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }
}
