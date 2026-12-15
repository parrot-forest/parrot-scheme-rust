//! Owned continuation retirement. Normal steps never rescan an ancestor path.
use super::{Bundle, Continuation, Dynamic, DynamicKind, Frame};
use crate::{Error, ErrorKind, Result};
use alloc::{boxed::Box, vec::Vec};
use fallible_collections::FallibleBox;

// Each link has a fixed size. Growing this stack never relocates older entries.
struct Link {
    task: Option<Task>,
    next: Option<Box<Link>>,
}
enum Task {
    Continuation(Continuation),
    Frame(Frame),
    Frames(Vec<Frame>),
    Dynamic(Dynamic),
    Dynamics(Vec<Dynamic>),
    Bundles(Vec<Bundle>),
    Values(Bundle),
}

pub(crate) struct RetiredContinuation {
    current: Option<Task>,
    pending: Option<Box<Link>>,
    spare: Option<Box<Link>>,
    spare_count: usize,
    bytes: usize,
}
impl RetiredContinuation {
    /// Taking ownership does not allocate, inspect, clone or drop any children.
    pub(crate) fn new(value: Continuation) -> Self {
        Self {
            current: Some(Task::Continuation(value)),
            pending: None,
            spare: None,
            spare_count: 0,
            bytes: 0,
        }
    }
    pub(super) fn frame(value: Frame) -> Self {
        Self::task(Task::Frame(value))
    }
    pub(super) fn dynamic(value: Dynamic) -> Self {
        Self::task(Task::Dynamic(value))
    }
    pub(super) fn values(value: Bundle) -> Self {
        Self::task(Task::Values(value))
    }
    fn task(task: Task) -> Self {
        Self {
            current: Some(task),
            pending: None,
            spare: None,
            spare_count: 0,
            bytes: 0,
        }
    }
    pub(crate) fn workspace_bytes(&self) -> usize {
        self.bytes
    }
    fn prepare(&mut self, count: usize, limit: usize) -> Result<()> {
        while self.spare_count < count {
            let size = core::mem::size_of::<Link>();
            if size > limit.saturating_sub(self.bytes) {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Continuation retirement workspace limit exceeded",
                ));
            }
            let mut link = <Box<_> as FallibleBox<_>>::try_new(Link {
                task: None,
                next: None,
            })
            .map_err(|_| {
                Error::allocation_failed("Continuation retirement stack allocation failed")
            })?;
            link.next = self.spare.take();
            self.spare = Some(link);
            self.spare_count += 1;
            self.bytes += size;
        }
        Ok(())
    }
    fn push(&mut self, task: Task) {
        let mut link = self.spare.take().expect("prepared retirement link");
        self.spare = link.next.take();
        self.spare_count -= 1;
        link.task = Some(task);
        link.next = self.pending.take();
        self.pending = Some(link);
    }
    fn pop(&mut self) -> Option<Task> {
        let mut link = self.pending.take()?;
        self.pending = link.next.take();
        let task = link.task.take();
        link.next = self.spare.take();
        self.spare = Some(link);
        self.spare_count += 1;
        task
    }
    /// One step expands one fixed-arity node, drops one leaf, or retires one
    /// fixed-size workspace link. An allocation refusal leaves the node owned.
    pub(crate) fn advance(&mut self, steps: usize, workspace_limit: usize) -> Result<bool> {
        for _ in 0..steps {
            if self.current.is_none() {
                self.current = self.pop();
                if self.current.is_some() {
                    continue;
                }
                if let Some(mut link) = self.spare.take() {
                    self.spare = link.next.take();
                    self.spare_count -= 1;
                    self.bytes -= core::mem::size_of::<Link>();
                    continue;
                }
                return Ok(true);
            }
            let needed = match self.current.as_ref().unwrap() {
                Task::Continuation(_) => 1,
                Task::Frame(Frame::Transfer { entering, .. }) => {
                    1 + usize::from(entering.is_some())
                }
                Task::Frames(v) if !v.is_empty() => 1,
                Task::Dynamics(v) if !v.is_empty() => 1,
                Task::Bundles(v) if !v.is_empty() => 1,
                _ => 0,
            };
            // All fallible operations precede moving any part of this node.
            self.prepare(needed, workspace_limit)?;
            match self.current.take().unwrap() {
                Task::Continuation(mut value) => {
                    self.push(Task::Dynamics(core::mem::take(&mut value.dynamic)));
                    self.current = Some(Task::Frames(core::mem::take(&mut value.frames)));
                }
                Task::Frames(mut frames) => {
                    if let Some(frame) = frames.pop() {
                        self.push(Task::Frames(frames));
                        self.current = Some(Task::Frame(frame));
                    }
                }
                Task::Dynamics(mut values) => {
                    if let Some(value) = values.pop() {
                        self.push(Task::Dynamics(values));
                        self.current = Some(Task::Dynamic(value));
                    }
                }
                Task::Bundles(mut values) => {
                    if let Some(value) = values.pop() {
                        self.push(Task::Bundles(values));
                        self.current = Some(Task::Values(value));
                    }
                }
                Task::Values(mut values) => {
                    values.pop();
                    if !values.is_empty() {
                        self.current = Some(Task::Values(values));
                    }
                }
                Task::Dynamic(dynamic) => {
                    if let DynamicKind::Wind { handlers, .. } = dynamic.kind {
                        self.current = Some(Task::Dynamics(handlers));
                    }
                }
                Task::Frame(frame) => {
                    self.current = match frame {
                        Frame::Code { stack, .. } => Some(Task::Bundles(stack)),
                        Frame::Preserve(values) => Some(Task::Values(values)),
                        Frame::WindEnter(value, _) | Frame::WindExit(value) => {
                            Some(Task::Dynamic(value))
                        }
                        Frame::Raised { dynamic, .. } => Some(Task::Dynamics(dynamic)),
                        Frame::Transfer {
                            target,
                            values,
                            entering,
                        } => {
                            self.push(Task::Values(values));
                            if let Some(value) = entering {
                                self.push(Task::Dynamic(value));
                            }
                            Some(Task::Continuation(*target))
                        }
                        _ => None,
                    };
                }
            }
        }
        Ok(self.current.is_none() && self.pending.is_none() && self.spare.is_none())
    }
}

// Synchronous Drop is a stack-safety fallback, NOT a scheduling slice. It may
// revisit ancestor paths when no allocator is available. No Rust recursion,
// no allocation, no user callbacks and no heap-slot lookup are required.
enum Cursor<'a> {
    Frames(&'a mut Vec<Frame>),
    Dynamics(&'a mut Vec<Dynamic>),
}
fn frame_children(frame: &mut Frame) -> Option<Cursor<'_>> {
    match frame {
        Frame::WindEnter(value, _) | Frame::WindExit(value) => dynamic_children(value),
        Frame::Raised { dynamic, .. } if !dynamic.is_empty() => Some(Cursor::Dynamics(dynamic)),
        Frame::Transfer {
            target, entering, ..
        } => {
            if !target.frames.is_empty() {
                Some(Cursor::Frames(&mut target.frames))
            } else if !target.dynamic.is_empty() {
                Some(Cursor::Dynamics(&mut target.dynamic))
            } else {
                entering.as_mut().and_then(dynamic_children)
            }
        }
        _ => None,
    }
}
fn dynamic_children(value: &mut Dynamic) -> Option<Cursor<'_>> {
    match &mut value.kind {
        DynamicKind::Wind { handlers, .. } if !handlers.is_empty() => {
            Some(Cursor::Dynamics(handlers))
        }
        _ => None,
    }
}
fn prune(mut cursor: Cursor<'_>) {
    loop {
        cursor = match cursor {
            Cursor::Frames(frames) => {
                if frame_children(frames.last_mut().unwrap()).is_none() {
                    frames.pop();
                    return;
                }
                frame_children(frames.last_mut().unwrap()).unwrap()
            }
            Cursor::Dynamics(values) => {
                if dynamic_children(values.last_mut().unwrap()).is_none() {
                    values.pop();
                    return;
                }
                dynamic_children(values.last_mut().unwrap()).unwrap()
            }
        };
    }
}
fn drop_frames(values: &mut Vec<Frame>) {
    while !values.is_empty() {
        prune(Cursor::Frames(values));
    }
}
fn drop_dynamics(values: &mut Vec<Dynamic>) {
    while !values.is_empty() {
        prune(Cursor::Dynamics(values));
    }
}
impl Drop for Continuation {
    fn drop(&mut self) {
        drop_frames(&mut self.frames);
        drop_dynamics(&mut self.dynamic);
    }
}
fn drop_task(mut task: Task) {
    match &mut task {
        Task::Frames(values) => drop_frames(values),
        Task::Dynamics(values) => drop_dynamics(values),
        Task::Frame(value) => {
            while let Some(children) = frame_children(value) {
                prune(children);
            }
        }
        Task::Dynamic(value) => {
            while let Some(children) = dynamic_children(value) {
                prune(children);
            }
        }
        _ => {} // Continuation has its own Drop; values and bundles have fixed depth.
    }
}
impl Drop for RetiredContinuation {
    fn drop(&mut self) {
        if let Some(task) = self.current.take() {
            drop_task(task);
        }
        while let Some(task) = self.pop() {
            drop_task(task);
        }
        while let Some(mut link) = self.spare.take() {
            self.spare = link.next.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Continuation, Frame, Vm};
    use crate::heap::{Object, Value};
    use alloc::vec;
    use core::num::NonZeroUsize;
    use triomphe::Arc;

    #[test]
    fn wide_continuation_release_yields_before_all_symbols_drop() {
        let mut vm = Vm::default();
        let symbol: Arc<str> = Arc::from("retirement-sentinel");
        vm.heap
            .alloc(Object::Continuation(Arc::new(Continuation {
                frames: vec![Frame::Preserve(vec![
                    Value::Symbol(symbol.clone().into());
                    4096
                ])],
                dynamic: vec![],
                activation: 0,
            })))
            .unwrap();
        let mut saw_release = false;
        for _ in 0..100_000 {
            let progress = vm.collect_garbage_slice(NonZeroUsize::MIN).unwrap();
            if Arc::strong_count(&symbol) < 4097 {
                assert!(progress.is_pending());
                assert!(
                    Arc::strong_count(&symbol) > 1,
                    "wide continuation dropped in one slice"
                );
                saw_release = true;
                break;
            }
        }
        assert!(saw_release);
        vm.try_collect_garbage().unwrap();
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fixture(depth: usize, width: usize, symbol: &triomphe::Arc<str>) -> Continuation {
    use crate::heap::Value;
    use alloc::vec;
    let mut value = Continuation {
        frames: vec![Frame::Code {
            function: 0,
            ip: 0,
            env: Value::Symbol(symbol.clone().into()),
            stack: vec![vec![Value::Symbol(symbol.clone().into()); width]],
        }],
        dynamic: vec![],
        activation: 0,
    };
    for _ in 0..depth {
        value = Continuation {
            frames: vec![Frame::Transfer {
                target: Box::new(value),
                values: vec![Value::Symbol(symbol.clone().into())],
                entering: Some(Dynamic {
                    id: 0,
                    kind: DynamicKind::Handler(Value::Symbol(symbol.clone().into())),
                }),
            }],
            dynamic: vec![],
            activation: 0,
        };
    }
    value
}

#[cfg(test)]
mod contracts {
    use super::*;
    use crate::heap::Value;
    use alloc::vec;
    use triomphe::Arc;

    fn drain(retired: &mut RetiredContinuation) -> usize {
        for count in 1..200_000 {
            if retired.advance(1, usize::MAX).unwrap() {
                assert_eq!(retired.workspace_bytes(), 0);
                return count;
            }
        }
        panic!("retirement did not complete");
    }

    #[test]
    fn nested_transfer_steps_are_linear_and_each_leaf_releases_once() {
        let symbol: Arc<str> = Arc::from("nested");
        let depth = 1024;
        let mut retired = RetiredContinuation::new(fixture(depth, 4096, &symbol));
        assert_eq!(retired.workspace_bytes(), 0);
        let mut steps = 0;
        loop {
            let before = Arc::strong_count(&symbol);
            let done = retired.advance(1, usize::MAX).unwrap();
            assert!(before - Arc::strong_count(&symbol) <= 4);
            steps += 1;
            assert!(steps <= 30 * depth + 5000);
            if done {
                break;
            }
        }
        assert_eq!(Arc::strong_count(&symbol), 1);
        assert_eq!(retired.workspace_bytes(), 0);
    }

    #[test]
    fn all_frame_kinds_and_nested_winds_retire_without_executing_handlers() {
        let symbol: Arc<str> = Arc::from("not-a-procedure");
        let v = || Value::Symbol(symbol.clone().into());
        let mut dynamic = Dynamic {
            id: 0,
            kind: DynamicKind::Handler(v()),
        };
        for _ in 0..1024 {
            dynamic = Dynamic {
                id: 0,
                kind: DynamicKind::Wind {
                    before: v(),
                    after: v(),
                    handlers: vec![dynamic],
                },
            };
        }
        let mut retired = RetiredContinuation::new(Continuation {
            frames: vec![
                Frame::Receiver(v()),
                Frame::ReaderPeek {
                    owner: v(),
                    offset: 0,
                    token: v(),
                    buffer: v(),
                },
                Frame::WindEnter(
                    Dynamic {
                        id: 0,
                        kind: DynamicKind::Handler(v()),
                    },
                    v(),
                ),
                Frame::WindExit(Dynamic {
                    id: 0,
                    kind: DynamicKind::Handler(v()),
                }),
                Frame::LibraryInitialized(0),
                Frame::HandlerExit(0),
                Frame::Raised {
                    dynamic: vec![dynamic],
                    continuable: false,
                },
            ],
            dynamic: vec![],
            activation: 0,
        });
        assert!(drain(&mut retired) < 20 * 1024);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }

    #[test]
    fn workspace_refusal_preserves_the_current_tree_and_retries() {
        let symbol: Arc<str> = Arc::from("owned");
        let mut retired = RetiredContinuation::new(fixture(32, 128, &symbol));
        let count = Arc::strong_count(&symbol);
        let error = retired.advance(1, 0).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(Arc::strong_count(&symbol), count);
        assert_eq!(retired.workspace_bytes(), 0);
        let limit = core::mem::size_of::<Link>() * 3;
        assert!(retired.advance(1024, limit).is_err());
        assert_eq!(retired.workspace_bytes(), limit);
        assert!(Arc::strong_count(&symbol) > 1);
        drain(&mut retired);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }

    #[test]
    fn dropping_at_each_intermediate_state_releases_all_ownership() {
        for steps in 0..150 {
            let symbol: Arc<str> = Arc::from("drop");
            let mut retired = RetiredContinuation::new(fixture(8, 16, &symbol));
            let _ = retired.advance(steps, usize::MAX).unwrap();
            drop(retired);
            assert_eq!(Arc::strong_count(&symbol), 1, "steps={steps}");
        }
    }

    #[cfg(feature = "std")]
    #[test]
    fn direct_and_partly_retired_drop_are_safe_on_a_small_native_stack() {
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(|| {
                for partial in [false, true] {
                    let symbol: Arc<str> = Arc::from("small-stack");
                    let value = fixture(2048, 1, &symbol);
                    if partial {
                        let mut retired = RetiredContinuation::new(value);
                        assert!(!retired.advance(512, usize::MAX).unwrap());
                        drop(retired);
                    } else {
                        drop(value);
                    }
                    assert_eq!(Arc::strong_count(&symbol), 1);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
