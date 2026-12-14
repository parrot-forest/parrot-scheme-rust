//! Iterative roots of execution frames, nested transfers and dynamic extents.
#[cfg(test)]
use super::Vm;
use super::control_state::State;
use super::{Activation, Bundle, Continuation, Dynamic, DynamicKind, Frame};
use crate::gc_work::{RootScan, TraceSink};
use crate::heap::Value;
use crate::{Cancellation, Error, ErrorKind, Result};
use alloc::{boxed::Box, vec::Vec};
use core::future::{Future, poll_fn};
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use spin::Mutex;
use triomphe::Arc;

#[derive(Clone, Copy)]
struct Control<'a> {
    library_initializers: &'a super::control_state::Initializers,
    record_uids: &'a [(Arc<str>, Value)],
    condition_types: &'a alloc::collections::BTreeMap<alloc::string::String, Value>,
    frames: &'a [Frame],
    dynamic: &'a [Dynamic],
    dynamic_update: &'a Option<super::dynamic_update::DynamicUpdate>,
    activations: &'a [Activation],
    expansion_escape: &'a Option<(Continuation, Bundle, Vec<Dynamic>)>,
    result: &'a Option<Bundle>,
    pending: &'a Option<(Value, Bundle)>,
    debug_failure_frames: &'a [(usize, Value)],
    last_code: Option<usize>,
    diagnostic_frame: &'a Option<Frame>,
}
impl<'a> From<&'a State> for Control<'a> {
    fn from(vm: &'a State) -> Self {
        Self {
            library_initializers: &vm.library_initializers,
            record_uids: &vm.record_uids,
            condition_types: &vm.condition_types,
            frames: &vm.frames,
            dynamic: &vm.dynamic,
            dynamic_update: &vm.dynamic_update,
            activations: &vm.activations,
            expansion_escape: &vm.expansion_escape,
            result: &vm.result,
            pending: &vm.pending,
            debug_failure_frames: &vm.debug_failure_frames,
            last_code: vm.last_code,
            diagnostic_frame: &vm.diagnostic_frame,
        }
    }
}

enum Node<'a> {
    Initializers(super::control_state::InitializerValues<'a>),
    Records(core::slice::Iter<'a, (Arc<str>, Value)>),
    Conditions(alloc::collections::btree_map::Values<'a, alloc::string::String, Value>),
    Control(Control<'a>, u8),
    Activations(core::slice::Iter<'a, Activation>),
    Activation(&'a Activation),
    Pending(&'a Value, &'a [Value]),
    DebugFrames(core::slice::Iter<'a, (usize, Value)>),
    Continuation(&'a Continuation),
    Frame(&'a Frame),
    Frames(core::slice::Iter<'a, Frame>),
    Dynamic(&'a Dynamic),
    Dynamics(core::slice::Iter<'a, Dynamic>),
    Bundles(core::slice::Iter<'a, Bundle>),
    Values(core::slice::Iter<'a, Value>),
    Value(&'a Value),
    Code(usize),
}
#[derive(Clone, Copy)]
enum Mode {
    Values,
    #[cfg(test)]
    Code,
    Both,
}
impl Mode {
    fn values(self) -> bool {
        match self {
            Self::Values | Self::Both => true,
            #[cfg(test)]
            Self::Code => false,
        }
    }
    fn code(self) -> bool {
        !matches!(self, Self::Values)
    }
}
enum Root {
    Value(Value),
    Code(usize),
}

struct Walk<'a> {
    pending: Vec<Node<'a>>,
    mode: Mode,
}
impl<'a> Walk<'a> {
    fn new(root: Node<'a>, mode: Mode) -> Result<Self> {
        let mut walk = Self {
            pending: Vec::new(),
            mode,
        };
        walk.add(root)?;
        Ok(walk)
    }
    fn add(&mut self, node: Node<'a>) -> Result<()> {
        self.pending
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Continuation root stack allocation failed"))?;
        self.pending.push(node);
        Ok(())
    }
    fn step(&mut self) -> Result<Option<Root>> {
        let Some(node) = self.pending.pop() else {
            return Ok(None);
        };
        match node {
            Node::Initializers(mut items) => {
                if let Some(value) = items.next() {
                    self.add(Node::Initializers(items))?;
                    self.add(Node::Value(value))?;
                }
            }
            Node::Records(mut items) => {
                if let Some((_, value)) = items.next() {
                    self.add(Node::Records(items))?;
                    self.add(Node::Value(value))?;
                }
            }
            Node::Conditions(mut items) => {
                if let Some(value) = items.next() {
                    self.add(Node::Conditions(items))?;
                    self.add(Node::Value(value))?;
                }
            }
            Node::Control(vm, stage) => {
                if stage < 13 {
                    self.add(Node::Control(vm, stage + 1))?;
                }
                match stage {
                    0 => self.add(Node::Frames(vm.frames.iter()))?,
                    1 => self.add(Node::Dynamics(vm.dynamic.iter()))?,
                    2 => self.add(Node::Activations(vm.activations.iter()))?,
                    3 => {
                        if let Some((target, values, dynamic)) = &vm.expansion_escape {
                            self.add(Node::Dynamics(dynamic.iter()))?;
                            self.add(Node::Values(values.iter()))?;
                            self.add(Node::Continuation(target))?;
                        }
                    }
                    4 => {
                        if let Some(values) = &vm.result {
                            self.add(Node::Values(values.iter()))?;
                        }
                    }
                    5 => {
                        if let Some((procedure, args)) = &vm.pending {
                            self.add(Node::Pending(procedure, args))?;
                        }
                    }
                    6 => self.add(Node::DebugFrames(vm.debug_failure_frames.iter()))?,
                    7 => {
                        if let Some(function) = vm.last_code {
                            self.add(Node::Code(function))?;
                        }
                    }
                    8 => {
                        if let Some(frame) = &vm.diagnostic_frame {
                            self.add(Node::Frame(frame))?;
                        }
                    }
                    9 => self.add(Node::Initializers(vm.library_initializers.values()))?,
                    10 => self.add(Node::Records(vm.record_uids.iter()))?,
                    11 => self.add(Node::Conditions(vm.condition_types.values()))?,
                    12 => {
                        if let Some(update) = vm.dynamic_update {
                            self.add(Node::Dynamics(update.handlers().iter()))?;
                        }
                    }
                    13 => {
                        if let Some(next) = vm.dynamic_update.as_ref().and_then(|u| u.successor()) {
                            self.add(Node::Value(&next.hook))?;
                            if let Some(entering) = &next.entering {
                                self.add(Node::Dynamic(entering))?;
                            }
                            if let Some(values) = &next.values {
                                self.add(Node::Values(values.iter()))?;
                            }
                            if let Some(target) = &next.target {
                                self.add(Node::Continuation(target))?;
                            }
                        }
                    }
                    _ => unreachable!("control root stage is bounded"),
                }
            }
            Node::Activations(mut activations) => {
                if let Some(activation) = activations.next() {
                    self.add(Node::Activations(activations))?;
                    self.add(Node::Activation(activation))?;
                }
            }
            Node::Activation(activation) => {
                if let Some(values) = &activation.result {
                    self.add(Node::Values(values.iter()))?;
                }
                if let Some((procedure, args)) = &activation.pending {
                    self.add(Node::Pending(procedure, args))?;
                }
                self.add(Node::Continuation(&activation.continuation))?;
            }
            Node::Pending(procedure, args) => {
                self.add(Node::Values(args.iter()))?;
                self.add(Node::Value(procedure))?;
            }
            Node::DebugFrames(mut frames) => {
                if let Some((function, environment)) = frames.next() {
                    self.add(Node::DebugFrames(frames))?;
                    self.add(Node::Value(environment))?;
                    self.add(Node::Code(*function))?;
                }
            }
            Node::Continuation(target) => {
                if self.mode.values() {
                    self.add(Node::Dynamics(target.dynamic.iter()))?;
                }
                self.add(Node::Frames(target.frames.iter()))?;
            }
            Node::Frame(frame) => match frame {
                Frame::Code {
                    function,
                    env,
                    stack,
                    ..
                } => {
                    if self.mode.values() {
                        self.add(Node::Bundles(stack.iter()))?;
                        self.add(Node::Value(env))?;
                    }
                    if self.mode.code() {
                        self.add(Node::Code(*function))?;
                    }
                }
                Frame::Receiver(value) => {
                    if self.mode.values() {
                        self.add(Node::Value(value))?;
                    }
                }
                Frame::ReaderPeek {
                    owner,
                    token,
                    buffer,
                    ..
                } => {
                    if self.mode.values() {
                        self.add(Node::Value(buffer))?;
                        self.add(Node::Value(token))?;
                        self.add(Node::Value(owner))?;
                    }
                }
                Frame::WindEnter(context, thunk) => {
                    if self.mode.values() {
                        self.add(Node::Value(thunk))?;
                        self.add(Node::Dynamic(context))?;
                    }
                }
                Frame::WindExit(context) => {
                    if self.mode.values() {
                        self.add(Node::Dynamic(context))?;
                    }
                }
                Frame::Preserve(values) => {
                    if self.mode.values() {
                        self.add(Node::Values(values.iter()))?;
                    }
                }
                Frame::Raised { dynamic, .. } => {
                    if self.mode.values() {
                        self.add(Node::Dynamics(dynamic.iter()))?;
                    }
                }
                Frame::Transfer {
                    target,
                    values,
                    entering,
                } => {
                    if self.mode.values() {
                        if let Some(context) = entering {
                            self.add(Node::Dynamic(context))?;
                        }
                        self.add(Node::Values(values.iter()))?;
                    }
                    self.add(Node::Continuation(target))?;
                }
                Frame::LibraryInitialized(_) | Frame::HandlerExit(_) => {}
            },
            Node::Dynamic(context) => match &context.kind {
                DynamicKind::Handler(handler) => self.add(Node::Value(handler))?,
                DynamicKind::Wind {
                    before,
                    after,
                    handlers,
                } => {
                    self.add(Node::Dynamics(handlers.iter()))?;
                    self.add(Node::Value(after))?;
                    self.add(Node::Value(before))?;
                }
            },
            Node::Frames(mut frames) => {
                if let Some(frame) = frames.next() {
                    self.add(Node::Frames(frames))?;
                    self.add(Node::Frame(frame))?;
                }
            }
            Node::Dynamics(mut entries) => {
                if let Some(entry) = entries.next() {
                    self.add(Node::Dynamics(entries))?;
                    self.add(Node::Dynamic(entry))?;
                }
            }
            Node::Bundles(mut bundles) => {
                if let Some(bundle) = bundles.next() {
                    self.add(Node::Bundles(bundles))?;
                    self.add(Node::Values(bundle.iter()))?;
                }
            }
            Node::Values(mut values) => {
                if let Some(value) = values.next() {
                    self.add(Node::Values(values))?;
                    return Ok(Some(Root::Value(value.clone())));
                }
            }
            Node::Value(value) => return Ok(Some(Root::Value(value.clone()))),
            Node::Code(function) => return Ok(Some(Root::Code(function))),
        }
        Ok(None)
    }
}

fn trace_values(
    root: Node<'_>,
    out: &mut impl TraceSink<Value>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    out.check()?;
    scan.checkpoint()?;
    let mut walk = Walk::new(root, Mode::Values)?;
    while !walk.pending.is_empty() {
        scan.visit()?;
        if let Some(Root::Value(value)) = walk.step()? {
            out.push(value);
        }
        out.check()?;
    }
    Ok(())
}
#[cfg(test)]
fn trace_code(
    root: Node<'_>,
    out: &mut impl TraceSink<usize>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    out.check()?;
    scan.checkpoint()?;
    let mut walk = Walk::new(root, Mode::Code)?;
    while !walk.pending.is_empty() {
        scan.visit()?;
        if let Some(Root::Code(function)) = walk.step()? {
            out.push(function);
        }
        out.check()?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn frame(
    value: &Frame,
    out: &mut impl TraceSink<Value>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    trace_values(Node::Frame(value), out, scan)
}

pub(super) fn continuation(
    value: &Continuation,
    out: &mut impl TraceSink<Value>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    trace_values(Node::Continuation(value), out, scan)
}
#[cfg(test)]
pub(super) fn continuation_code(
    value: &Continuation,
    out: &mut impl TraceSink<usize>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    trace_code(Node::Continuation(value), out, scan)
}

// Synchronous reference path used to compare the owned cursor in tests.
#[cfg(test)]
pub(super) fn control(
    vm: &Vm,
    values: &mut impl TraceSink<Value>,
    code: &mut impl TraceSink<usize>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    values.check()?;
    code.check()?;
    scan.checkpoint()?;
    let mut walk = Walk::new(Node::Control(Control::from(&*vm.control), 0), Mode::Both)?;
    while !walk.pending.is_empty() {
        scan.visit()?;
        match walk.step()? {
            Some(Root::Value(value)) => values.push(value),
            Some(Root::Code(function)) => code.push(function),
            None => {}
        }
        values.check()?;
        code.check()?;
    }
    Ok(())
}

struct Page {
    roots: [Option<Root>; 64],
    len: usize,
    visits: usize,
}
impl Page {
    fn new() -> Self {
        Self {
            roots: core::array::from_fn(|_| None),
            len: 0,
            visits: 0,
        }
    }
}
type Mailbox = Arc<CursorStorage>;
struct CursorStorage {
    source: Source,
    page: Mutex<Option<Page>>,
    retired: Option<super::retirement::RetiredContinuation>,
}
enum Source {
    Retired,
    Continuation(Arc<Continuation>),
    Control(Arc<State>),
}
async fn walk_owned(mailbox: Mailbox) -> Result<()> {
    // The shared block owns the source once. The pinned traversal only borrows
    // it, so withdrawing the future cannot destroy the last continuation owner.
    let node = match &mailbox.source {
        Source::Retired => unreachable!("retired cursor cannot start tracing"),
        Source::Continuation(source) => Node::Continuation(source),
        Source::Control(source) => Node::Control(Control::from(&**source), 0),
    };
    let mut walk = Walk::new(node, Mode::Both)?;
    loop {
        let mut page = Page::new();
        while page.visits < 64 && !walk.pending.is_empty() {
            if let Some(root) = walk.step()? {
                page.roots[page.len] = Some(root);
                page.len += 1;
            }
            page.visits += 1;
        }
        *mailbox.page.lock() = Some(page);
        if walk.pending.is_empty() {
            return Ok(());
        }
        let mut yielded = false;
        poll_fn(|_| {
            if yielded {
                Poll::Ready(())
            } else {
                yielded = true;
                Poll::Pending
            }
        })
        .await;
    }
}

pub(crate) struct OwnedRoots {
    future: Option<Pin<Box<dyn Future<Output = Result<()>> + Send + Sync>>>,
    mailbox: Mailbox,
    failed: bool,
    complete: bool,
    #[cfg(test)]
    visits: usize,
}
impl OwnedRoots {
    pub(crate) fn new(source: Arc<Continuation>) -> Result<Self> {
        Self::from_source(Source::Continuation(source))
    }
    pub(super) fn control(source: Arc<State>) -> Result<Self> {
        Self::from_source(Source::Control(source))
    }
    fn from_source(source: Source) -> Result<Self> {
        let mailbox = Arc::try_new(CursorStorage {
            source,
            page: Mutex::new(None),
            retired: None,
        })
        .map_err(|_| Error::allocation_failed("Continuation root page allocation failed"))?;
        let future = walk_owned(mailbox.clone());
        let future = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(future)
            .map_err(|_| Error::allocation_failed("Continuation root cursor allocation failed"))?;
        Ok(Self {
            future: Some(Box::into_pin(future)),
            mailbox,
            failed: false,
            complete: false,
            #[cfg(test)]
            visits: 0,
        })
    }
    pub(crate) fn retirement_workspace_bytes(&self) -> usize {
        self.mailbox
            .retired
            .as_ref()
            .map_or(0, |r| r.workspace_bytes())
    }
    /// Retire a withdrawn heap continuation cursor. The first slice only
    /// releases the traversal and hands off its source in the existing block.
    pub(crate) fn retire_slice(&mut self, workspace_limit: usize) -> Result<bool> {
        if let Some(future) = self.future.take() {
            drop(future);
            self.failed = true;
            let storage = Arc::get_mut(&mut self.mailbox)
                .expect("only the private future shares cursor storage");
            // At most one 64-root page; never combine it with tree traversal.
            storage.page.get_mut().take();
            match core::mem::replace(&mut storage.source, Source::Retired) {
                Source::Continuation(source) => {
                    if let Some(last) = Arc::into_unique(source) {
                        let value = triomphe::UniqueArc::into_inner(last);
                        storage.retired = Some(super::retirement::RetiredContinuation::new(value));
                    }
                }
                // Active control cursors always have their Storage owner.
                Source::Control(_) | Source::Retired => {}
            }
            return Ok(storage.retired.is_none());
        }
        let storage =
            Arc::get_mut(&mut self.mailbox).expect("retired cursor has no traversal owner");
        match &mut storage.retired {
            Some(retired) => retired.advance(64, workspace_limit),
            None => Ok(true),
        }
    }

    pub(crate) fn advance(
        &mut self,
        values: &mut impl TraceSink<Value>,
        code: &mut impl TraceSink<usize>,
        cancellation: Option<&Cancellation>,
    ) -> Result<bool> {
        if self.failed || self.future.is_none() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Failed continuation root cursor cannot resume",
            ));
        }
        let result = self.advance_inner(values, code, cancellation);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn advance_inner(
        &mut self,
        values: &mut impl TraceSink<Value>,
        code: &mut impl TraceSink<usize>,
        cancellation: Option<&Cancellation>,
    ) -> Result<bool> {
        values.check()?;
        code.check()?;
        if let Some(token) = cancellation {
            token.check()?;
        }
        if self.complete {
            return Ok(true);
        }
        let ready = match self
            .future
            .as_mut()
            .expect("active cursor has a traversal")
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => {
                result?;
                true
            }
            Poll::Pending => false,
        };
        let page = self.mailbox.page.lock().take();
        if let Some(page) = page {
            #[cfg(test)]
            {
                self.visits += page.visits;
            }
            for root in page.roots.into_iter().take(page.len).flatten() {
                match root {
                    Root::Value(value) => values.push(value),
                    Root::Code(function) => code.push(function),
                }
                values.check()?;
                code.check()?;
            }
        }
        if let Some(token) = cancellation {
            token.check()?;
        }
        self.complete = ready;
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::{Function, Op};
    use crate::gc_work::Worklist;
    use crate::heap::{CollectionProgress, Heap, Object};
    use alloc::vec;

    fn value(id: usize) -> Value {
        Value::Object(id)
    }

    #[test]
    fn combined_vm_control_walk_includes_activations_escape_results_and_diagnostics() {
        fn code(function: usize, env: usize, stack: Vec<Bundle>) -> Frame {
            Frame::Code {
                function,
                ip: 0,
                env: value(env),
                stack,
            }
        }
        let mut vm = Vm::new(Default::default()).unwrap();
        vm.control.library_initializers.clear();
        vm.control.record_uids.clear();
        vm.control.condition_types.clear();
        vm.control.frames = vec![code(100, 0, vec![vec![value(1)]])];
        vm.control.dynamic = vec![handler(2)];
        vm.control.activations = vec![Activation {
            continuation: Continuation {
                frames: vec![code(101, 3, vec![])],
                dynamic: vec![handler(4)],
                activation: 1,
            },
            pending: Some((value(5), vec![value(6)])),
            pending_successor: false,
            delivery_pending: false,
            result: Some(vec![value(7)]),
            exit_status: None,
            statistics: Default::default(),
            cancelled: false,
        }];
        vm.control.expansion_escape = Some((
            Continuation {
                frames: vec![code(102, 8, vec![])],
                dynamic: vec![handler(9)],
                activation: 0,
            },
            vec![value(10)],
            vec![handler(11)],
        ));
        vm.control.result = Some(vec![value(12)]);
        vm.control.pending = Some((value(13), vec![value(14)]));
        vm.control.debug_failure_frames = vec![(103, value(15)), (104, value(16))];
        vm.control.last_code = Some(105);
        vm.control.diagnostic_frame = Some(code(106, 17, vec![vec![value(18)]]));
        let mut values = Vec::new();
        let mut functions = Vec::new();
        control(&vm, &mut values, &mut functions, &mut RootScan::new(None)).unwrap();
        assert_eq!(values, (0..19).map(value).collect::<Vec<_>>());
        assert_eq!(functions, (100..107).collect::<Vec<_>>());
        vm.control.begin().unwrap();
        let mut resumed_values = Vec::new();
        let mut resumed_functions = Vec::new();
        while !vm
            .control
            .advance(&mut resumed_values, &mut resumed_functions, None)
            .unwrap()
        {}
        assert_eq!(values, resumed_values);
        assert_eq!(functions, resumed_functions);
        vm.control.discard();
    }

    #[test]
    fn invalidation_and_cancellation_drop_old_borrows_before_a_fresh_attempt() {
        let mut heap = Heap::new(32, 8 << 20);
        let keep = heap.alloc(Object::Eof).unwrap();
        let source = Arc::new(Continuation {
            frames: vec![Frame::Preserve(vec![keep.clone(); 8192])],
            dynamic: vec![],
            activation: 0,
        });
        let root = heap.alloc(Object::Continuation(source.clone())).unwrap();
        for cancelled in [false, true] {
            heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
                .unwrap();
            assert_eq!(
                heap.advance_collection(&[], 1, None).unwrap(),
                CollectionProgress::Pending
            );
            assert_eq!(Arc::strong_count(&source), 3);
            if cancelled {
                let token = Cancellation::default();
                token.cancel();
                assert_eq!(
                    heap.advance_collection(&[], 1, Some(&token))
                        .unwrap_err()
                        .kind,
                    ErrorKind::Cancelled
                );
            } else {
                heap.alloc(Object::Eof).unwrap();
                assert_eq!(
                    heap.advance_collection(&[], 1, None).unwrap(),
                    CollectionProgress::Invalidated
                );
            }
            assert!(heap.get(&keep).is_ok());
            assert_eq!(Arc::strong_count(&source), 3);
            heap.collect(vec![root.clone()]);
            assert!(heap.get(&keep).is_ok());
            assert_eq!(Arc::strong_count(&source), 2);
        }
    }
    fn handler(id: usize) -> Dynamic {
        Dynamic {
            id: id as u64,
            kind: DynamicKind::Handler(value(id)),
        }
    }
    fn wind(before: usize, after: usize, nested: usize) -> Dynamic {
        Dynamic {
            id: before as u64,
            kind: DynamicKind::Wind {
                before: value(before),
                after: value(after),
                handlers: vec![handler(nested)],
            },
        }
    }
    fn drain(source: Arc<Continuation>) -> (Vec<Value>, Vec<usize>, usize) {
        let mut cursor = OwnedRoots::new(source).unwrap();
        let mut values = Vec::new();
        let mut code = Vec::new();
        for _ in 0..100_000 {
            let before = cursor.visits;
            let done = cursor.advance(&mut values, &mut code, None).unwrap();
            assert!((1..=64).contains(&(cursor.visits - before)));
            if done {
                let visits = cursor.visits;
                assert!(cursor.advance(&mut values, &mut code, None).unwrap());
                assert_eq!(cursor.visits, visits);
                return (values, code, visits);
            }
        }
        panic!("continuation traversal did not finish");
    }

    #[test]
    fn every_frame_and_nested_dynamic_root_preserves_value_and_code_order() {
        let source = Arc::new(Continuation {
            frames: vec![
                Frame::Code {
                    function: 7,
                    ip: 0,
                    env: value(0),
                    stack: vec![vec![], vec![value(1), value(2)]],
                },
                Frame::Receiver(value(3)),
                Frame::ReaderPeek {
                    owner: value(4),
                    offset: 0,
                    token: value(5),
                    buffer: value(6),
                },
                Frame::WindEnter(wind(7, 8, 9), value(10)),
                Frame::WindExit(handler(11)),
                Frame::Preserve(vec![value(12)]),
                Frame::Raised {
                    dynamic: vec![handler(13)],
                    continuable: true,
                },
                Frame::Transfer {
                    target: Box::new(Continuation {
                        frames: vec![Frame::Code {
                            function: 8,
                            ip: 0,
                            env: value(14),
                            stack: vec![vec![value(15)]],
                        }],
                        dynamic: vec![handler(16)],
                        activation: 1,
                    }),
                    values: vec![value(17)],
                    entering: Some(wind(18, 19, 20)),
                },
                Frame::LibraryInitialized(44),
                Frame::HandlerExit(55),
            ],
            dynamic: vec![handler(21)],
            activation: 0,
        });
        let mut values = Vec::new();
        let mut code = Vec::new();
        source.roots(&mut values, &mut RootScan::new(None)).unwrap();
        source
            .code_roots(&mut code, &mut RootScan::new(None))
            .unwrap();
        assert_eq!(values, (0..22).map(value).collect::<Vec<_>>());
        assert_eq!(code, [7, 8]);
        let (paged_values, paged_code, _) = drain(source);
        assert_eq!(paged_values, values);
        assert_eq!(paged_code, code);
    }

    #[test]
    fn wide_operands_and_empty_bundles_share_the_position_budget() {
        for stack in [vec![(0..8192).map(value).collect()], vec![vec![]; 8192]] {
            let empty = stack.len() == 8192;
            let source = Arc::new(Continuation {
                frames: vec![Frame::Code {
                    function: 9,
                    ip: 0,
                    env: Value::Nil,
                    stack,
                }],
                dynamic: vec![],
                activation: 0,
            });
            let mut cursor = OwnedRoots::new(source.clone()).unwrap();
            let mut values = Vec::new();
            let mut code = Vec::new();
            assert!(!cursor.advance(&mut values, &mut code, None).unwrap());
            assert_eq!(cursor.visits, 64);
            let (values, code, visits) = drain(source);
            assert_eq!(code, [9]);
            assert_eq!(values.len(), if empty { 1 } else { 8193 });
            assert!(visits > 8192 && visits < 3 * 8192);
        }
    }

    #[test]
    fn deep_transfer_and_wind_trees_are_iterative_and_do_not_replay_prefixes() {
        let depth = 4096;
        let mut target = Continuation {
            frames: vec![Frame::Code {
                function: 23,
                ip: 0,
                env: value(42),
                stack: vec![],
            }],
            dynamic: vec![],
            activation: 0,
        };
        for _ in 0..depth {
            target = Continuation {
                frames: vec![Frame::Transfer {
                    target: Box::new(target),
                    values: vec![],
                    entering: None,
                }],
                dynamic: vec![],
                activation: 0,
            };
        }
        let source = Arc::new(target);
        let (values, code, visits) = drain(source.clone());
        assert_eq!(values, [value(42)]);
        assert_eq!(code, [23]);
        assert!(visits <= 12 * depth);
        let mut target = Arc::try_unwrap(source).unwrap();
        while let Some(Frame::Transfer { target: next, .. }) = target.frames.pop() {
            target = *next;
        }

        let mut context = handler(42);
        for _ in 0..depth {
            context = Dynamic {
                id: 0,
                kind: DynamicKind::Wind {
                    before: Value::Nil,
                    after: Value::Nil,
                    handlers: vec![context],
                },
            };
        }
        let source = Arc::new(Continuation {
            frames: vec![],
            dynamic: vec![context],
            activation: 0,
        });
        let (values, code, visits) = drain(source.clone());
        assert!(code.is_empty());
        assert_eq!(values.last(), Some(&value(42)));
        assert_eq!(values.len(), depth * 2 + 1);
        assert!(visits <= 12 * depth);
        let mut context = Arc::try_unwrap(source).unwrap().dynamic.pop().unwrap();
        while let DynamicKind::Wind { mut handlers, .. } = context.kind {
            context = handlers.pop().unwrap();
        }
    }

    struct Refusing<T> {
        values: Vec<T>,
        at: usize,
        cancellation: Option<Cancellation>,
    }
    impl<T: Clone> TraceSink<T> for Refusing<T> {
        fn push(&mut self, value: T) {
            self.values.push(value);
            if let Some(token) = &self.cancellation {
                token.cancel();
            }
        }
        fn check(&self) -> Result<()> {
            if self.values.len() >= self.at {
                Err(Error::allocation_failed("test output refused"))
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn cancellation_or_either_failed_sink_poison_the_cursor_and_retry_is_complete() {
        let source = Arc::new(Continuation {
            frames: (0..8192)
                .map(|id| Frame::Code {
                    function: id,
                    ip: 0,
                    env: value(id),
                    stack: vec![],
                })
                .collect(),
            dynamic: vec![],
            activation: 0,
        });
        for (heap_at, code_at, cancel) in [
            (0, usize::MAX, false),
            (3, usize::MAX, false),
            (usize::MAX, 3, false),
            (usize::MAX, usize::MAX, true),
        ] {
            let token = Cancellation::default();
            let mut values = Refusing {
                values: Vec::new(),
                at: heap_at,
                cancellation: cancel.then(|| token.clone()),
            };
            let mut code = Refusing {
                values: Vec::new(),
                at: code_at,
                cancellation: None,
            };
            let mut cursor = OwnedRoots::new(source.clone()).unwrap();
            let kind = cursor
                .advance(&mut values, &mut code, Some(&token))
                .unwrap_err()
                .kind;
            assert_eq!(
                kind,
                if cancel {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Resource
                }
            );
            let before = (values.values.len(), code.values.len());
            assert_eq!(
                cursor
                    .advance(&mut values, &mut code, None)
                    .unwrap_err()
                    .kind,
                ErrorKind::State
            );
            assert_eq!((values.values.len(), code.values.len()), before);
            assert!(before.0 + before.1 <= 64);
        }
        let (values, code, _) = drain(source);
        assert_eq!(values, (0..8192).map(value).collect::<Vec<_>>());
        assert_eq!(code, (0..8192).collect::<Vec<_>>());
    }

    #[test]
    fn heap_continuation_yields_and_keeps_late_values_and_code_without_copying_the_snapshot() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<OwnedRoots>();
        let mut heap = Heap::new(32, 8 << 20);
        let keep = heap.alloc(Object::Eof).unwrap();
        let discard = heap.alloc(Object::Eof).unwrap();
        let mut values = vec![Value::Nil; 8192];
        values[8191] = keep.clone();
        let source = Arc::new(Continuation {
            frames: vec![
                Frame::Preserve(values),
                Frame::Code {
                    function: 0,
                    ip: 0,
                    env: keep.clone(),
                    stack: vec![],
                },
            ],
            dynamic: vec![],
            activation: 0,
        });
        let root = heap.alloc(Object::Continuation(source.clone())).unwrap();
        let functions = [
            Function {
                code: vec![Op::Closure(1)].into(),
                ..Default::default()
            },
            Function::default(),
        ];
        heap.begin_collection(vec![root].into(), Worklist::new(), functions.len(), None)
            .unwrap();
        for _ in 0..100 {
            assert_eq!(
                heap.advance_collection(&functions, 1, None).unwrap(),
                CollectionProgress::Pending
            );
            assert_eq!(heap.collections, 0);
            assert!(heap.get(&discard).is_ok());
        }
        assert_eq!(Arc::strong_count(&source), 3);
        let mut done = false;
        for _ in 0..1000 {
            if heap.advance_collection(&functions, 1, None).unwrap() == CollectionProgress::Complete
            {
                done = true;
                break;
            }
        }
        assert!(done);
        assert_eq!(heap.finish_collection().unwrap(), [true, true]);
        assert!(heap.get(&keep).is_ok());
        assert!(heap.get(&discard).is_err());
        assert_eq!(Arc::strong_count(&source), 2);
    }
}

#[cfg(test)]
mod continuation_source_tests {
    use super::*;
    use crate::gc_work::Worklist;
    struct Refuse {
        count: usize,
    }
    impl TraceSink<Value> for Refuse {
        fn push(&mut self, _: Value) {
            self.count += 1;
        }
        fn check(&self) -> Result<()> {
            if self.count >= 3 {
                Err(Error::allocation_failed("refused test sink"))
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn continuation_source_all_cursor_states_keep_unique_payload_until_retirement() {
        for state in 0..5 {
            let symbol = Arc::<str>::from("cursor-state-owner");
            let mut cursor = OwnedRoots::new(Arc::new(super::super::retirement::fixture(
                32, 4096, &symbol,
            )))
            .unwrap();
            match state {
                0 => {}
                1 => {
                    assert!(
                        !cursor
                            .advance(&mut Worklist::new(), &mut Worklist::new(), None)
                            .unwrap()
                    );
                }
                2 => {
                    let token = Cancellation::default();
                    token.cancel();
                    assert_eq!(
                        cursor
                            .advance(&mut Worklist::new(), &mut Worklist::new(), Some(&token))
                            .unwrap_err()
                            .kind,
                        ErrorKind::Cancelled
                    );
                }
                3 => {
                    let mut sink = Refuse { count: 0 };
                    let mut refused = false;
                    for _ in 0..1000 {
                        match cursor.advance(&mut sink, &mut Worklist::new(), None) {
                            Err(error) => {
                                assert_eq!(error.kind, ErrorKind::Resource);
                                refused = true;
                                break;
                            }
                            Ok(false) => {}
                            Ok(true) => panic!("source completed before refusing its roots"),
                        }
                    }
                    assert!(refused);
                }
                4 => {
                    let mut complete = false;
                    for _ in 0..1000 {
                        if cursor
                            .advance(&mut Worklist::new(), &mut Worklist::new(), None)
                            .unwrap()
                        {
                            complete = true;
                            break;
                        }
                    }
                    assert!(complete);
                }
                _ => unreachable!(),
            }
            let count = Arc::strong_count(&symbol);
            assert!(count >= 4097);
            assert!(!cursor.retire_slice(0).unwrap());
            assert_eq!(
                Arc::strong_count(&symbol),
                count,
                "source handoff released payload"
            );
            assert_eq!(cursor.retirement_workspace_bytes(), 0);
            assert_eq!(
                cursor.retire_slice(0).unwrap_err().kind,
                ErrorKind::Resource
            );
            assert_eq!(Arc::strong_count(&symbol), count);
            assert_eq!(
                cursor
                    .advance(&mut Worklist::new(), &mut Worklist::new(), None)
                    .unwrap_err()
                    .kind,
                ErrorKind::State
            );
            let mut done = false;
            for _ in 0..10000 {
                let before = Arc::strong_count(&symbol);
                done = cursor.retire_slice(usize::MAX).unwrap();
                assert!(before - Arc::strong_count(&symbol) <= 256);
                if done {
                    break;
                }
            }
            assert!(done);
            assert_eq!(cursor.retirement_workspace_bytes(), 0);
            assert_eq!(Arc::strong_count(&symbol), 1);
            assert!(cursor.retire_slice(0).unwrap());
        }
    }
    #[test]
    fn continuation_source_retirement_does_not_modify_a_shared_owner() {
        let symbol = Arc::<str>::from("shared-cursor-owner");
        let source = Arc::new(super::super::retirement::fixture(64, 4096, &symbol));
        let expected = Arc::strong_count(&symbol);
        let mut cursor = OwnedRoots::new(source.clone()).unwrap();
        assert_eq!(Arc::strong_count(&source), 2);
        assert!(
            !cursor
                .advance(&mut Worklist::new(), &mut Worklist::new(), None)
                .unwrap()
        );
        assert!(cursor.retire_slice(0).unwrap());
        assert_eq!(Arc::strong_count(&source), 1);
        assert_eq!(Arc::strong_count(&symbol), expected);
        let mut fresh = OwnedRoots::new(source.clone()).unwrap();
        for _ in 0..1000 {
            if fresh
                .advance(&mut Worklist::new(), &mut Worklist::new(), None)
                .unwrap()
            {
                break;
            }
        }
        assert!(fresh.complete);
        drop(fresh);
        drop(source);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }
    #[cfg(feature = "std")]
    #[test]
    fn continuation_source_direct_and_interrupted_drop_are_safe_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(96 << 10)
            .spawn(|| {
                for rounds in [0, 1, 2, 20, 100] {
                    let symbol = Arc::<str>::from("drop-cursor-owner");
                    let mut cursor = OwnedRoots::new(Arc::new(super::super::retirement::fixture(
                        512, 128, &symbol,
                    )))
                    .unwrap();
                    for _ in 0..rounds {
                        cursor.retire_slice(usize::MAX).unwrap();
                    }
                    drop(cursor);
                    assert_eq!(Arc::strong_count(&symbol), 1);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
