//! Retire source origin and macro-expansion graphs without recursive Drop.
//! Only the private owner is dismantled; shared branches remain immutable.
use crate::{Error, ErrorKind, Result, SourceExpansion, SourceSpan};
use alloc::boxed::Box;
use fallible_collections::FallibleBox;
use triomphe::{Arc, UniqueArc};

enum Task {
    Span(SourceSpan),
    SharedSpan(Arc<SourceSpan>),
    Expansion(SourceExpansion),
    SharedExpansion(Arc<SourceExpansion>),
}
struct Link {
    task: Option<Task>,
    next: Option<Box<Link>>,
}
pub(crate) struct RetiredSource {
    current: Option<Task>,
    pending: Option<Box<Link>>,
    spare: Option<Box<Link>>,
    bytes: usize,
}
impl RetiredSource {
    pub(crate) fn new(span: SourceSpan) -> Self {
        Self {
            current: Some(Task::Span(span)),
            pending: None,
            spare: None,
            bytes: 0,
        }
    }
    pub(crate) fn workspace_bytes(&self) -> usize {
        self.bytes
    }
    fn prepare(&mut self, limit: usize) -> Result<()> {
        if self.spare.is_none() {
            let size = core::mem::size_of::<Link>();
            if size > limit.saturating_sub(self.bytes) {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Source retirement workspace limit exceeded",
                ));
            }
            self.spare = Some(
                <Box<_> as FallibleBox<_>>::try_new(Link {
                    task: None,
                    next: None,
                })
                .map_err(|_| {
                    Error::allocation_failed("Source retirement stack allocation failed")
                })?,
            );
            self.bytes += size;
        }
        Ok(())
    }
    fn push(&mut self, task: Task) {
        let mut link = self.spare.take().expect("prepared source retirement link");
        self.spare = link.next.take();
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
        task
    }
    /// Each unit unwraps one owner, releases one fixed-arity node, or moves or
    /// frees one fixed-size work link. No source subtree is cloned or rescanned.
    pub(crate) fn advance(&mut self, steps: usize, limit: usize) -> Result<bool> {
        for _ in 0..steps {
            if self.current.is_none() {
                self.current = self.pop();
                if self.current.is_some() {
                    continue;
                }
                if let Some(mut link) = self.spare.take() {
                    self.spare = link.next.take();
                    self.bytes -= core::mem::size_of::<Link>();
                    continue;
                }
                return Ok(true);
            }
            let needs_link = match self.current.as_ref().unwrap() {
                Task::Span(span) => span.origin.is_some() && span.expansion.is_some(),
                Task::Expansion(_) => true,
                _ => false,
            };
            // A failed allocation leaves the node and all its children owned.
            if needs_link {
                self.prepare(limit)?;
            }
            self.current = match self.current.take().unwrap() {
                Task::Span(mut span) => {
                    let origin = span.origin.take().map(Task::SharedSpan);
                    let expansion = span.expansion.take().map(Task::SharedExpansion);
                    match (origin, expansion) {
                        (Some(origin), Some(expansion)) => {
                            self.push(expansion);
                            Some(origin)
                        }
                        (origin, expansion) => origin.or(expansion),
                    }
                }
                Task::SharedSpan(span) => Arc::into_unique(span)
                    .map(UniqueArc::into_inner)
                    .map(Task::Span),
                Task::SharedExpansion(event) => Arc::into_unique(event)
                    .map(UniqueArc::into_inner)
                    .map(Task::Expansion),
                Task::Expansion(event) => {
                    self.push(Task::Span(event.definition));
                    Some(Task::Span(event.invocation))
                }
            };
        }
        Ok(self.current.is_none() && self.pending.is_none() && self.spare.is_none())
    }
}

fn has_children(span: &SourceSpan) -> bool {
    span.origin.is_some() || span.expansion.is_some()
}
// Relinquish a shared edge atomically. If the other owners have just gone,
// reinstall the same allocation so the iterative walker handles its children.
fn relinquish_shared<T>(edge: &mut Option<Arc<T>>) -> bool {
    if edge.as_ref().is_some_and(|owner| !owner.is_unique()) {
        *edge = Arc::into_unique(edge.take().unwrap()).map(UniqueArc::shareable);
        return edge.is_none();
    }
    false
}
// Emergency Drop may revisit ancestors, but allocates no stack or heap storage.
// It is a synchronous stack-safety fallback, not a bounded scheduling operation.
fn prune(mut span: &mut SourceSpan) {
    loop {
        if span.origin.is_some() {
            if relinquish_shared(&mut span.origin) {
                return;
            }
            let descend = Arc::get_mut(span.origin.as_mut().unwrap())
                .is_some_and(|child| has_children(child));
            if !descend {
                span.origin.take();
                return;
            }
            span = Arc::get_mut(span.origin.as_mut().unwrap()).unwrap();
        } else if span.expansion.is_some() {
            if relinquish_shared(&mut span.expansion) {
                return;
            }
            let branch = Arc::get_mut(span.expansion.as_mut().unwrap()).map_or(0, |event| {
                if has_children(&event.invocation) {
                    1
                } else if has_children(&event.definition) {
                    2
                } else {
                    0
                }
            });
            if branch == 0 {
                span.expansion.take();
                return;
            }
            let event = Arc::get_mut(span.expansion.as_mut().unwrap()).unwrap();
            span = if branch == 1 {
                &mut event.invocation
            } else {
                &mut event.definition
            };
        } else {
            return;
        }
    }
}
fn clear(span: &mut SourceSpan) {
    while has_children(span) {
        prune(span);
    }
}
fn drop_task(task: Task) {
    match task {
        Task::Span(mut span) => clear(&mut span),
        Task::SharedSpan(span) => {
            if let Some(mut span) = Arc::into_unique(span) {
                clear(&mut span);
            }
        }
        Task::Expansion(mut event) => {
            clear(&mut event.invocation);
            clear(&mut event.definition);
        }
        Task::SharedExpansion(event) => {
            if let Some(mut event) = Arc::into_unique(event) {
                clear(&mut event.invocation);
                clear(&mut event.definition);
            }
        }
    }
}
impl Drop for RetiredSource {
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

#[cfg(feature = "test-support")]
pub struct SourceRetirementProbe(RetiredSource);
#[cfg(feature = "test-support")]
impl SourceRetirementProbe {
    pub fn new(span: SourceSpan) -> Self {
        Self(RetiredSource::new(span))
    }
    pub fn step(&mut self, limit: usize) -> Result<bool> {
        self.0.advance(64, limit)
    }
    pub fn workspace_bytes(&self) -> usize {
        self.0.workspace_bytes()
    }
}

#[cfg(test)]
mod source_retirement_tests {
    use super::*;
    use crate::{SourceIdentity, SourceRevision};
    use alloc::string::String;

    fn leaf(revision: &SourceRevision) -> SourceSpan {
        SourceSpan {
            name: crate::SourceName::from_static("retire"),
            source: Some(revision.clone()),
            start_byte: 0,
            end_byte: 0,
            line: 1,
            column: 1,
            origin: None,
            expansion: None,
        }
    }
    fn tree(depth: usize, revision: &SourceRevision) -> SourceSpan {
        let mut span = leaf(revision);
        for _ in 0..depth {
            span = SourceSpan {
                origin: Some(Arc::new(span)),
                expansion: Some(Arc::new(SourceExpansion {
                    keyword: String::new(),
                    invocation: leaf(revision),
                    definition: leaf(revision),
                })),
                ..leaf(revision)
            };
        }
        span
    }
    fn revision() -> SourceRevision {
        SourceRevision::try_new(SourceIdentity::text("retire", "")).unwrap()
    }
    fn drain(retired: &mut RetiredSource) -> usize {
        for n in 1..200_000 {
            if retired.advance(1, usize::MAX).unwrap() {
                return n;
            }
        }
        panic!("source retirement failed to converge")
    }
    #[test]
    fn source_retirement_branches_are_linear_and_bounded() {
        let revision = revision();
        let mut retired = RetiredSource::new(tree(1024, &revision));
        let mut steps = 0;
        loop {
            let before = revision.strong_count();
            let done = retired.advance(1, usize::MAX).unwrap();
            assert!(before - revision.strong_count() <= 1);
            steps += 1;
            assert!(steps <= 16 * 1024);
            if done {
                break;
            }
        }
        assert_eq!(revision.strong_count(), 1);
        assert_eq!(retired.workspace_bytes(), 0);
    }
    #[test]
    fn source_retirement_shared_branches_remain_unchanged() {
        let revision = revision();
        let shared = Arc::new(tree(128, &revision));
        let before = revision.strong_count();
        let mut retired = RetiredSource::new(SourceSpan {
            origin: Some(shared.clone()),
            ..leaf(&revision)
        });
        drain(&mut retired);
        assert_eq!(Arc::strong_count(&shared), 1);
        assert_eq!(revision.strong_count(), before);
        assert!(shared.origin.is_some() && shared.expansion.is_some());
        drop(RetiredSource::new(Arc::try_unwrap(shared).unwrap()));
        assert_eq!(revision.strong_count(), 1);
    }
    #[test]
    fn source_retirement_workspace_rejection_preserves_partial_links_and_retries() {
        let revision = revision();
        let mut retired = RetiredSource::new(tree(128, &revision));
        let before = revision.strong_count();
        assert_eq!(retired.advance(1, 0).unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(revision.strong_count(), before);
        let limit = 3 * core::mem::size_of::<Link>();
        assert_eq!(
            retired.advance(1024, limit).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(retired.workspace_bytes(), limit);
        assert!(revision.strong_count() > 1);
        drain(&mut retired);
        assert_eq!(revision.strong_count(), 1);
        assert_eq!(retired.workspace_bytes(), 0);
    }
    #[test]
    fn source_retirement_dropping_each_intermediate_state_releases_all_sources() {
        for steps in 0..150 {
            let revision = revision();
            let mut retired = RetiredSource::new(tree(16, &revision));
            retired.advance(steps, usize::MAX).unwrap();
            drop(retired);
            assert_eq!(revision.strong_count(), 1, "step {steps}");
        }
    }
    #[cfg(feature = "std")]
    #[test]
    fn source_retirement_small_stack_drop_handles_deep_origin_and_expansion_graphs() {
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(|| {
                for partial in [false, true] {
                    let revision = revision();
                    let mut span = tree(2048, &revision);
                    for _ in 0..1024 {
                        span = SourceSpan {
                            expansion: Some(Arc::new(SourceExpansion {
                                keyword: String::new(),
                                invocation: span,
                                definition: leaf(&revision),
                            })),
                            ..leaf(&revision)
                        };
                    }
                    let mut retired = RetiredSource::new(span);
                    if partial {
                        assert!(!retired.advance(4096, usize::MAX).unwrap());
                    }
                    drop(retired);
                    assert_eq!(revision.strong_count(), 1);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
