//! Own execution roots once, freezing only while an incremental trace exists.
use super::{Activation, Bundle, Continuation, Dynamic, Frame, root_trace::OwnedRoots};
use crate::name_table::NameTable;
use crate::{Cancellation, Error, ErrorKind, Result, gc_work::TraceSink, heap::Value};
use alloc::{boxed::Box, vec::Vec};
use core::ops::{Deref, DerefMut};
use triomphe::Arc;

/// Rarely populated retirement slots (~24.5 KiB).
/// Pre-allocated in `Isolated` VMs (`Storage::new()`) so OOM error-path tests
/// never allocate on failure; lazily allocated in `Shared` VMs (`Storage::new_lazy()`)
/// so idle Scheme Actors pay only 8 bytes.
#[derive(Default)]
pub(super) struct RetirementStorage {
    pub(super) retired_debug: super::debug_retirement::Slots,
    pub(super) retired_reset: super::reset_retirement::Slots,
    pub(super) retired_execution: super::execution_retirement::Slots,
    pub(super) retired_admission: super::admission_retirement::Slots,
    pub(super) retired_native: [Option<crate::native_work::PendingWork>;
        super::execution_retirement::MAX_EXPANSION_DEPTH + 1],
}

impl RetirementStorage {
    pub(super) fn is_empty(&self) -> bool {
        self.retired_debug.iter().all(Option::is_none)
            && self.retired_reset.iter().all(Option::is_none)
            && self.retired_execution.iter().all(Option::is_none)
            && self.retired_admission.iter().all(Option::is_none)
            && self.retired_native.iter().all(Option::is_none)
    }
}

#[derive(Default)]
pub(crate) struct State {
    // Reserve error ownership slots in this existing heap block, not in the
    // by-value Vm carried through nested compiler/expansion stack frames.
    pub(super) retirement: Option<Box<RetirementStorage>>,
    pub(super) import_buffers: Vec<Bundle>,
    pub(super) library_initializers: Initializers,
    pub(crate) record_uids: crate::records::uid::Registry,
    pub(crate) condition_types: NameTable<Value>,
    pub(super) frames: Vec<Frame>,
    pub(super) dynamic: Vec<Dynamic>,
    pub(super) dynamic_update: Option<super::dynamic_update::DynamicUpdate>,
    pub(super) activations: Vec<Activation>,
    pub(super) expansion_escape: Option<(Continuation, Bundle, Vec<Dynamic>)>,
    pub(super) result: Option<Bundle>,
    pub(super) delivery_pending: bool,
    pub(crate) pending: Option<(Value, Bundle)>,
    // Internal tail dispatch continues the already charged Scheme operation.
    pub(super) pending_successor: bool,
    pub(super) debug_failure_frames: Vec<(usize, Value)>,
    pub(super) last_code: Option<usize>,
    pub(super) diagnostic_frame: Option<Frame>,
}

// Library IDs are sparse after code collection. Sorted storage retains lookup
// and iteration order while allowing reservation before publication. Mutation
// may shift entries; cooperative table mutation is tracked separately.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SparseTable<T>(Vec<(usize, T)>);
pub(crate) type Initializers = SparseTable<Value>;
impl<T> Default for SparseTable<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<T> SparseTable<T> {
    pub(crate) fn try_reserve(&mut self, additional: usize) -> Result<()> {
        self.0
            .try_reserve(additional)
            .map_err(|_| Error::allocation_failed("Cannot reserve library metadata table"))
    }
    pub(crate) fn insert_reserved(&mut self, key: usize, value: T) -> Option<T> {
        match self.0.binary_search_by_key(&key, |entry| entry.0) {
            Ok(index) => Some(core::mem::replace(&mut self.0[index].1, value)),
            Err(index) => {
                assert!(
                    self.0.len() < self.0.capacity(),
                    "library metadata capacity reserved before publication"
                );
                self.0.insert(index, (key, value));
                None
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn insert(&mut self, key: usize, value: T) -> Option<T> {
        self.try_reserve(1).unwrap();
        self.insert_reserved(key, value)
    }
    pub(crate) fn get(&self, key: &usize) -> Option<&T> {
        self.0
            .binary_search_by_key(key, |entry| entry.0)
            .ok()
            .map(|i| &self.0[i].1)
    }
    pub(crate) fn contains_key(&self, key: &usize) -> bool {
        self.get(key).is_some()
    }
    pub(crate) fn remove(&mut self, key: &usize) -> Option<T> {
        self.0
            .binary_search_by_key(key, |entry| entry.0)
            .ok()
            .map(|i| self.0.remove(i).1)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
    #[cfg(test)]
    pub(crate) fn keys(&self) -> impl DoubleEndedIterator<Item = &usize> {
        self.0.iter().map(|entry| &entry.0)
    }
    pub(crate) fn values(&self) -> TableValues<'_, T> {
        TableValues(self.0.iter())
    }
}
impl<T> core::ops::Index<&usize> for SparseTable<T> {
    type Output = T;
    fn index(&self, key: &usize) -> &T {
        self.get(key).expect("existing library metadata")
    }
}
pub(crate) struct TableValues<'a, T>(core::slice::Iter<'a, (usize, T)>);
pub(crate) type InitializerValues<'a> = TableValues<'a, Value>;
impl<'a, T> Iterator for TableValues<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|entry| &entry.1)
    }
}

// The only second owner is our private trace future. A mutable borrow drops
// that future before exposing State. Readers (including the debugger) always
// see the same state, without copying frames or moving them out of the VM.
pub(crate) struct Storage {
    state: Arc<State>,
    trace: Option<OwnedRoots>,
    valid: bool,
}
impl State {
    #[inline]
    pub(super) fn retirement(&self) -> Option<&RetirementStorage> {
        self.retirement.as_deref()
    }

    #[inline]
    pub(super) fn retirement_mut(&mut self) -> &mut RetirementStorage {
        self.retirement
            .get_or_insert_with(|| Box::new(RetirementStorage::default()))
    }

    #[inline]
    pub(super) fn release_empty_retirement(&mut self) {
        if self.retirement.as_deref().is_some_and(RetirementStorage::is_empty) {
            self.retirement = None;
        }
    }
}

impl Storage {
    /// Pre-allocate retirement slots so `Isolated` VMs can transfer ownership
    /// on OOM error paths without requesting additional heap memory.
    pub(super) fn new() -> Result<Self> {
        let mut state = State::default();
        let retirement = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(
            RetirementStorage::default(),
        )
        .map_err(|_| Error::allocation_failed("VM control state allocation failed"))?;
        state.retirement = Some(retirement);
        Ok(Self {
            state: Arc::try_new(state)
                .map_err(|_| Error::allocation_failed("VM control state allocation failed"))?,
            trace: None,
            valid: false,
        })
    }

    /// Slim control state for high-density `Shared` VMs: retirement slots stay
    /// `None` (~8 bytes instead of ~24.5 KiB) until an error/reset path actually needs them.
    pub(super) fn new_lazy() -> Result<Self> {
        Ok(Self {
            state: Arc::try_new(State::default())
                .map_err(|_| Error::allocation_failed("VM control state allocation failed"))?,
            trace: None,
            valid: false,
        })
    }
    pub(super) fn begin(&mut self) -> Result<()> {
        self.discard();
        self.trace = Some(OwnedRoots::control(self.state.clone())?);
        self.valid = true;
        Ok(())
    }
    pub(super) fn advance(
        &mut self,
        values: &mut impl TraceSink<Value>,
        code: &mut impl TraceSink<usize>,
        cancellation: Option<&Cancellation>,
    ) -> Result<bool> {
        if !self.valid {
            return Err(Error::try_message(
                ErrorKind::State,
                "VM control trace invalidated",
            ));
        }
        self.trace
            .as_mut()
            .expect("valid control trace")
            .advance(values, code, cancellation)
    }
    pub(super) fn trace_valid(&self) -> bool {
        self.valid
    }
    pub(super) fn discard(&mut self) {
        self.trace = None;
        self.valid = false;
    }
    #[cfg(test)]
    pub(super) fn trace(
        &mut self,
        values: &mut impl TraceSink<Value>,
        code: &mut impl TraceSink<usize>,
        cancellation: Option<&Cancellation>,
    ) -> Result<()> {
        self.begin()?;
        let result = (|| {
            while !self.advance(values, code, cancellation)? {}
            Ok(())
        })();
        self.discard();
        result
    }
}
impl Deref for Storage {
    type Target = State;
    fn deref(&self) -> &State {
        &self.state
    }
}
impl DerefMut for Storage {
    fn deref_mut(&mut self) -> &mut State {
        self.discard();
        Arc::get_mut(&mut self.state).expect("only the private root cursor shares VM control state")
    }
}

#[cfg(test)]
mod tests {
    use super::super::Vm;
    use super::*;
    use alloc::{format, string::String, vec};

    #[test]
    fn library_record_and_condition_tables_share_bounded_pages() {
        let mut state = Storage::new().unwrap();
        for i in 0..4096 {
            state.library_initializers.insert(i, Value::Object(i));
            state.record_uids.push((
                crate::heap::SymbolName::from(format!("r{i:04}")),
                Value::Object(i + 4096),
            ));
            state
                .condition_types
                .try_set(
                    format!("c{i:04}"),
                    Value::Object(i + 8192),
                    "test condition",
                )
                .unwrap();
        }
        state.begin().unwrap();
        let mut values = Vec::new();
        let mut code = Vec::new();
        let mut rounds = 0;
        loop {
            let before = values.len();
            let done = state.advance(&mut values, &mut code, None).unwrap();
            assert!(values.len() - before <= 64);
            rounds += 1;
            if done {
                break;
            }
        }
        assert!((384..=390).contains(&rounds));
        assert_eq!(values, (0..12288).map(Value::Object).collect::<Vec<_>>());
        assert!(code.is_empty());
        for kind in 0..3 {
            state.begin().unwrap();
            while !state
                .advance(&mut Vec::new(), &mut Vec::new(), None)
                .unwrap()
            {}
            match kind {
                0 => {
                    state.library_initializers.insert(0, Value::Object(20000));
                }
                1 => state.record_uids.first_mut().1 = Value::Object(20001),
                _ => {
                    state
                        .condition_types
                        .try_set(
                            String::from("c0000"),
                            Value::Object(20002),
                            "test condition",
                        )
                        .unwrap();
                }
            }
            assert_eq!(
                state
                    .advance(&mut Vec::new(), &mut Vec::new(), None)
                    .unwrap_err()
                    .kind,
                ErrorKind::State
            );
            let mut values = Vec::new();
            state.trace(&mut values, &mut Vec::new(), None).unwrap();
            assert!(values.contains(&Value::Object(20000 + kind)));
        }
    }

    #[test]
    fn table_tail_objects_survive_collection_then_retire_after_unpublication() {
        use crate::heap::Object;
        let mut vm = Vm::new(Default::default()).unwrap();
        let a = vm.heap.alloc(Object::Vector(vec![].into(), false)).unwrap();
        let b = vm.heap.alloc(Object::Vector(vec![].into(), false)).unwrap();
        let c = vm.heap.alloc(Object::Vector(vec![].into(), false)).unwrap();
        vm.control
            .library_initializers
            .insert(usize::MAX, a.clone());
        vm.control
            .record_uids
            .push((crate::heap::SymbolName::from("table-root-tail"), b.clone()));
        vm.control
            .condition_types
            .try_set(String::from("table-root-tail"), c.clone(), "test condition")
            .unwrap();
        vm.try_collect_garbage().unwrap();
        for value in [&a, &b, &c] {
            assert!(vm.heap.get(value).is_ok());
        }
        vm.control.library_initializers.remove(&usize::MAX);
        vm.control.record_uids.clear();
        vm.control
            .condition_types
            .retain(|name, _| name != "table-root-tail");
        vm.try_collect_garbage().unwrap();
        for value in [&a, &b, &c] {
            assert!(vm.heap.get(value).is_err());
        }
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    #[test]
    fn wide_control_roots_pause_without_copying_or_hiding_live_frames() {
        let mut state = Storage::new().unwrap();
        state
            .frames
            .push(Frame::Preserve((0..8192).map(Value::Object).collect()));
        let frames = state.frames.as_ptr();
        let Frame::Preserve(values) = &state.frames[0] else {
            unreachable!()
        };
        let operands = values.as_ptr();
        state.begin().unwrap();
        assert_eq!(Arc::strong_count(&state.state), 2);
        let mut out = Vec::new();
        let mut code = Vec::new();
        let mut rounds = 0;
        loop {
            let before = out.len();
            let done = state.advance(&mut out, &mut code, None).unwrap();
            rounds += 1;
            assert!(out.len() - before <= 64);
            assert_eq!(frames, state.frames.as_ptr());
            let Frame::Preserve(values) = &state.frames[0] else {
                unreachable!()
            };
            assert_eq!(operands, values.as_ptr());
            if done {
                break;
            }
        }
        assert!(rounds > 128);
        assert_eq!(out, (0..8192).map(Value::Object).collect::<Vec<_>>());
        assert!(code.is_empty());
        state.discard();
        assert_eq!(Arc::strong_count(&state.state), 1);
    }

    #[test]
    fn same_length_control_writes_invalidate_before_exposing_mutability() {
        for field in 0..9 {
            let mut state = Storage::new().unwrap();
            state.frames = vec![Frame::Receiver(Value::Object(1)); 256];
            state.pending = Some((Value::Object(2), vec![]));
            state.result = Some(vec![Value::Object(3)]);
            state.begin().unwrap();
            assert!(
                !state
                    .advance(&mut Vec::new(), &mut Vec::new(), None)
                    .unwrap()
            );
            match field {
                0 => state.frames[0] = Frame::Receiver(Value::Object(10)),
                1 => state.dynamic.clear(),
                2 => state.activations.clear(),
                3 => state.expansion_escape = None,
                4 => state.pending = Some((Value::Object(20), vec![])),
                5 => state.result = Some(vec![Value::Object(30)]),
                6 => state.debug_failure_frames.push((0, Value::Object(40))),
                7 => state.last_code = Some(42),
                8 => state.diagnostic_frame = Some(Frame::Receiver(Value::Object(50))),
                _ => unreachable!(),
            }
            assert_eq!(Arc::strong_count(&state.state), 1);
            assert_eq!(
                state
                    .advance(&mut Vec::new(), &mut Vec::new(), None)
                    .unwrap_err()
                    .kind,
                ErrorKind::State
            );
            let mut values = Vec::new();
            let mut functions = Vec::new();
            state.trace(&mut values, &mut functions, None).unwrap();
            match field {
                0 => assert!(values.contains(&Value::Object(10))),
                4 => assert!(values.contains(&Value::Object(20))),
                5 => assert!(values.contains(&Value::Object(30))),
                6 => assert!(values.contains(&Value::Object(40))),
                7 => assert!(functions.contains(&42)),
                8 => assert!(values.contains(&Value::Object(50))),
                _ => {}
            }
        }
    }

    #[test]
    fn completed_control_trace_is_still_invalidated_by_a_later_write() {
        let mut state = Storage::new().unwrap();
        state.result = Some(vec![Value::Object(1)]);
        state.begin().unwrap();
        while !state
            .advance(&mut Vec::new(), &mut Vec::new(), None)
            .unwrap()
        {}
        state.result = Some(vec![Value::Object(2)]);
        assert_eq!(
            state
                .advance(&mut Vec::new(), &mut Vec::new(), None)
                .unwrap_err()
                .kind,
            ErrorKind::State
        );
        state.begin().unwrap();
        let mut values = Vec::new();
        while !state.advance(&mut values, &mut Vec::new(), None).unwrap() {}
        assert_eq!(values, [Value::Object(2)]);
    }

    #[test]
    fn debugger_reads_are_unchanged_and_vm_resume_abandons_paused_control_trace() {
        let mut vm = Vm::new(Default::default()).unwrap();
        vm.enable_interaction().unwrap();
        vm.start("(+ 20 22)").unwrap();
        let event = format!("{:?}", vm.debug_event());
        let snapshot = format!("{:?}", vm.debug_snapshot(None));
        let instructions = vm.stats.instructions;
        vm.control.begin().unwrap();
        vm.control
            .advance(&mut Vec::new(), &mut Vec::new(), None)
            .unwrap();
        assert_eq!(event, format!("{:?}", vm.debug_event()));
        assert_eq!(snapshot, format!("{:?}", vm.debug_snapshot(None)));
        assert_eq!(instructions, vm.stats.instructions);
        loop {
            match vm.run_slice(1).unwrap() {
                super::super::RunState::Complete(result) => {
                    assert_eq!(result.values, ["42"]);
                    break;
                }
                super::super::RunState::Yielded => {}
                #[cfg(feature = "std")]
                super::super::RunState::Waiting { .. } => panic!("unexpected host wait"),
            }
        }
        assert_eq!(Arc::strong_count(&vm.control.state), 1);
        assert!(vm.control.trace.is_none());
    }

    #[test]
    fn cancellation_and_both_output_failures_release_borrows_and_allow_retry() {
        struct Fail;
        impl<T: Clone> TraceSink<T> for Fail {
            fn push(&mut self, _: T) {}
            fn check(&self) -> Result<()> {
                Err(Error::allocation_failed("refused control root output"))
            }
        }
        let mut state = Storage::new().unwrap();
        state.frames = vec![Frame::Receiver(Value::Object(7)); 1024];
        for mode in 0..3 {
            let token = Cancellation::default();
            if mode == 0 {
                token.cancel();
            }
            let result = match mode {
                0 => state.trace(&mut Vec::new(), &mut Vec::new(), Some(&token)),
                1 => state.trace(&mut Fail, &mut Vec::new(), None),
                _ => state.trace(&mut Vec::new(), &mut Fail, None),
            };
            assert_eq!(
                result.unwrap_err().kind,
                if mode == 0 {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Resource
                }
            );
            assert_eq!(Arc::strong_count(&state.state), 1);
            assert_eq!(state.frames.len(), 1024);
            let mut values = Vec::new();
            state.trace(&mut values, &mut Vec::new(), None).unwrap();
            assert_eq!(values, vec![Value::Object(7); 1024]);
        }
        fn is_send<T: Send>() {}
        is_send::<Storage>();
    }
}
