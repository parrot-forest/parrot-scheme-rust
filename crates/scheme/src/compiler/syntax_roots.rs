//! Syntax roots use one iterative walker for synchronous and suspended callers.
//! The owned future borrows only its own immutable source, never the VM or heap.
use super::{Pattern as RulePattern, Rule, Transformer};
use crate::compiler::{Datum, Instructions, Op};
use crate::gc_work::{RootScan, TraceSink};
use crate::heap::Value;
use crate::syntax::{Pattern, Plan, Template};
use crate::{Cancellation, Error, ErrorKind, Result};
use alloc::{boxed::Box, vec::Vec};
use core::future::{Future, poll_fn};
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use spin::Mutex;
use triomphe::Arc;

enum Node<'a> {
    Datum(&'a Datum),
    Plan(&'a Plan),
    Pattern(&'a Pattern),
    Template(&'a Template),
    Transformer(&'a Transformer),
    Rule(&'a Rule),
    RulePattern(&'a RulePattern),
    Data(core::slice::Iter<'a, Datum>),
    Patterns(core::slice::Iter<'a, (Pattern, bool)>),
    Templates(core::slice::Iter<'a, (Template, usize)>),
    Rules(core::slice::Iter<'a, Rule>),
    RulePatterns(core::slice::Iter<'a, (RulePattern, bool)>),
}

struct Walk<'a> {
    pending: Vec<Node<'a>>,
}
impl<'a> Walk<'a> {
    fn new(root: Node<'a>) -> Result<Self> {
        let mut walk = Self {
            pending: Vec::new(),
        };
        walk.add(root)?;
        Ok(walk)
    }
    fn add(&mut self, node: Node<'a>) -> Result<()> {
        self.pending
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Syntax root stack allocation failed"))?;
        self.pending.push(node);
        Ok(())
    }
    // A cursor is itself a position. Wide containers never enqueue all children.
    // Each step expands at most three fixed branches and emits at most one root.
    fn step(&mut self) -> Result<Option<Value>> {
        let Some(node) = self.pending.pop() else {
            return Ok(None);
        };
        match node {
            Node::Datum(datum) => match datum {
                Datum::Embedded(value) => return Ok(Some(value.clone())),
                Datum::SyntaxPlan(plan) => self.add(Node::Plan(plan))?,
                Datum::PatternBody(body) => self.add(Node::Datum(&body.expression))?,
                Datum::RecordSetup(record) => {
                    self.add(Node::Datum(&record.constructor_expression))?;
                    self.add(Node::Datum(&record.type_expression))?;
                }
                Datum::List(items, tail, _) => {
                    if let Some(tail) = tail {
                        self.add(Node::Datum(tail))?;
                    }
                    self.add(Node::Data(items.iter()))?;
                }
                Datum::Vector(items, _) => self.add(Node::Data(items.iter()))?,
                Datum::Unspecified
                | Datum::Boolean(..)
                | Datum::Symbol(..)
                | Datum::Identifier(_)
                | Datum::Core(_)
                | Datum::Builtin(_)
                | Datum::Constant(_)
                | Datum::Literal(..) => {}
            },
            Node::Plan(plan) => match plan {
                Plan::Pattern { pattern, .. } => self.add(Node::Pattern(pattern))?,
                Plan::Template(template) => self.add(Node::Template(template))?,
                Plan::Derived(transformer) => self.add(Node::Transformer(transformer))?,
            },
            Node::Pattern(pattern) => match pattern {
                Pattern::Literal(syntax) => self.add(Node::Datum(&syntax.datum))?,
                Pattern::List(items, tail) => {
                    if let Some(tail) = tail {
                        self.add(Node::Pattern(tail))?;
                    }
                    self.add(Node::Patterns(items.iter()))?;
                }
                Pattern::Vector(items) => self.add(Node::Patterns(items.iter()))?,
                Pattern::Any | Pattern::Variable(_) | Pattern::Constant(_) => {}
            },
            Node::Template(template) => match template {
                Template::Constant(syntax) => self.add(Node::Datum(&syntax.datum))?,
                Template::List(items, tail, _) => {
                    if let Some(tail) = tail {
                        self.add(Node::Template(tail))?;
                    }
                    self.add(Node::Templates(items.iter()))?;
                }
                Template::Vector(items, _) => self.add(Node::Templates(items.iter()))?,
                Template::Variable { .. } => {}
            },
            Node::Transformer(transformer) => {
                if let Some(rule) = &transformer.setter {
                    self.add(Node::Rule(rule))?;
                }
                if let Some(rule) = &transformer.getter {
                    self.add(Node::Rule(rule))?;
                }
                self.add(Node::Rules(transformer.rules.iter()))?;
            }
            Node::Rule(rule) => {
                self.add(Node::Datum(&rule.template))?;
                self.add(Node::RulePattern(&rule.pattern))?;
            }
            Node::RulePattern(pattern) => match pattern {
                RulePattern::Literal(datum) => self.add(Node::Datum(datum))?,
                RulePattern::List(items, tail) => {
                    if let Some(tail) = tail {
                        self.add(Node::RulePattern(tail))?;
                    }
                    self.add(Node::RulePatterns(items.iter()))?;
                }
                RulePattern::Vector(items) => self.add(Node::RulePatterns(items.iter()))?,
                RulePattern::Any | RulePattern::Variable(_) | RulePattern::Constant(_) => {}
            },
            Node::Data(mut items) => {
                if let Some(item) = items.next() {
                    self.add(Node::Data(items))?;
                    self.add(Node::Datum(item))?;
                }
            }
            Node::Patterns(mut items) => {
                if let Some((item, _)) = items.next() {
                    self.add(Node::Patterns(items))?;
                    self.add(Node::Pattern(item))?;
                }
            }
            Node::Templates(mut items) => {
                if let Some((item, _)) = items.next() {
                    self.add(Node::Templates(items))?;
                    self.add(Node::Template(item))?;
                }
            }
            Node::Rules(mut items) => {
                if let Some(item) = items.next() {
                    self.add(Node::Rules(items))?;
                    self.add(Node::Rule(item))?;
                }
            }
            Node::RulePatterns(mut items) => {
                if let Some((item, _)) = items.next() {
                    self.add(Node::RulePatterns(items))?;
                    self.add(Node::RulePattern(item))?;
                }
            }
        }
        Ok(None)
    }
}

fn trace(root: Node<'_>, out: &mut impl TraceSink<Value>, scan: &mut RootScan<'_>) -> Result<()> {
    out.check()?;
    scan.checkpoint()?;
    let mut walk = Walk::new(root)?;
    while !walk.pending.is_empty() {
        scan.visit()?;
        if let Some(value) = walk.step()? {
            out.push(value);
        }
        out.check()?;
    }
    Ok(())
}

pub(crate) fn datum(
    datum: &Datum,
    out: &mut impl TraceSink<Value>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    trace(Node::Datum(datum), out, scan)
}

pub(crate) fn plan(
    plan: &Plan,
    out: &mut impl TraceSink<Value>,
    scan: &mut RootScan<'_>,
) -> Result<()> {
    trace(Node::Plan(plan), out, scan)
}

pub(crate) enum Source {
    Datum(Arc<Datum>),
    Plan(Arc<Plan>),
    Code(Instructions, usize),
}
impl Source {
    fn root(&self) -> Node<'_> {
        match self {
            Self::Datum(datum) => Node::Datum(datum),
            Self::Plan(plan) => Node::Plan(plan),
            Self::Code(code, ip) => match &code[*ip] {
                Op::SyntaxPlan(plan) => Node::Plan(plan),
                _ => unreachable!("syntax cursor starts at a syntax instruction"),
            },
        }
    }
}

struct Page {
    values: [Option<Value>; 64],
    len: usize,
    visits: usize,
}
impl Page {
    fn new() -> Self {
        Self {
            values: core::array::from_fn(|_| None),
            len: 0,
            visits: 0,
        }
    }
}
type Mailbox = Arc<CursorStorage>;
struct CursorStorage {
    source: Option<Source>,
    page: Mutex<Option<Page>>,
    retired: Option<super::retirement::RetiredSyntax>,
}
impl Source {
    fn retire(self) -> super::retirement::RetiredSyntax {
        use super::retirement::RetiredSyntax;
        match self {
            Self::Datum(value) => RetiredSyntax::datum(value),
            Self::Plan(value) => RetiredSyntax::plan(value),
            Self::Code(value, _) => RetiredSyntax::code(value),
        }
    }
}
impl Drop for CursorStorage {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            drop(source.retire());
        }
    }
}

async fn walk_owned(mailbox: Mailbox) -> Result<()> {
    let mut walk = Walk::new(mailbox.source.as_ref().expect("live syntax source").root())?;
    loop {
        let mut page = Page::new();
        while page.visits < 64 && !walk.pending.is_empty() {
            if let Some(value) = walk.step()? {
                page.values[page.len] = Some(value);
                page.len += 1;
            }
            page.visits += 1;
        }
        *mailbox.page.lock() = Some(page);
        if walk.pending.is_empty() {
            return Ok(());
        }
        // This is a manually polled traversal, not an executor task. All borrows
        // are into the source held once by the shared block across yields.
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
    pub(crate) fn new(source: Source) -> Result<Self> {
        let mailbox = Arc::try_new(CursorStorage {
            source: Some(source),
            page: Mutex::new(None),
            retired: None,
        })
        .map_err(|_| Error::allocation_failed("Syntax root page allocation failed"))?;
        let future = walk_owned(mailbox.clone());
        let future = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(future)
            .map_err(|_| Error::allocation_failed("Syntax root cursor allocation failed"))?;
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
            .map_or(0, super::retirement::RetiredSyntax::workspace_bytes)
    }
    pub(crate) fn retire_slice(&mut self, limit: usize) -> Result<bool> {
        if let Some(future) = self.future.take() {
            drop(future);
            self.failed = true;
            let storage = Arc::get_mut(&mut self.mailbox).expect("private syntax cursor storage");
            storage.page.get_mut().take();
            storage.retired = storage.source.take().map(Source::retire);
            return Ok(storage.retired.is_none());
        }
        let storage = Arc::get_mut(&mut self.mailbox).expect("retired syntax traversal");
        match &mut storage.retired {
            Some(retired) => retired.advance(64, limit),
            None => Ok(true),
        }
    }
    pub(crate) fn advance(
        &mut self,
        out: &mut impl TraceSink<Value>,
        cancellation: Option<&Cancellation>,
    ) -> Result<bool> {
        if self.failed || self.future.is_none() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Failed syntax root cursor cannot resume",
            ));
        }
        let result = self.advance_inner(out, cancellation);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn advance_inner(
        &mut self,
        out: &mut impl TraceSink<Value>,
        cancellation: Option<&Cancellation>,
    ) -> Result<bool> {
        out.check()?;
        if let Some(token) = cancellation {
            token.check()?;
        }
        if self.complete {
            return Ok(true);
        }
        let ready = match self
            .future
            .as_mut()
            .expect("live syntax traversal")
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
            for value in page.values.into_iter().take(page.len).flatten() {
                out.push(value);
                out.check()?;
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
    use crate::syntax::{Context as SyntaxContext, Wrapped};
    use alloc::vec;

    fn wrapped(datum: Datum) -> Box<Wrapped> {
        Box::new(Wrapped {
            datum: Arc::new(datum),
            context: Arc::new(SyntaxContext::default()),
        })
    }
    fn leaf(id: usize) -> Datum {
        Datum::Embedded(Value::Object(id))
    }
    fn drain(source: Source) -> (Vec<Value>, usize, usize) {
        let mut cursor = OwnedRoots::new(source).unwrap();
        let mut values = Vec::new();
        for pages in 1..100_000 {
            let before = cursor.visits;
            let done = cursor.advance(&mut values, None).unwrap();
            assert!((1..=64).contains(&(cursor.visits - before)));
            if done {
                let visits = cursor.visits;
                assert!(cursor.advance(&mut values, None).unwrap());
                assert_eq!(cursor.visits, visits);
                return (values, visits, pages);
            }
        }
        panic!("syntax traversal did not finish")
    }

    #[test]
    fn wide_empty_syntax_pages_count_positions_and_make_linear_progress() {
        for source in [
            Source::Datum(Arc::new(Datum::Vector(
                vec![Datum::Unspecified; 8192],
                None,
            ))),
            Source::Plan(Arc::new(Plan::Pattern {
                pattern: Pattern::Vector(vec![(Pattern::Any, false); 8192]),
                variables: vec![],
            })),
            Source::Plan(Arc::new(Plan::Template(Template::Vector(
                vec![
                    (
                        Template::Variable {
                            index: 0,
                            axes: 0..0
                        },
                        0
                    );
                    8192
                ],
                None,
            )))),
        ] {
            let (roots, visits, pages) = drain(source);
            assert!(roots.is_empty());
            assert!((16_386..=16_387).contains(&visits));
            assert_eq!(pages, visits.div_ceil(64));
        }
    }

    #[test]
    fn nested_datum_plans_records_and_derived_rules_keep_every_root_in_order() {
        let rule = |pattern, template| Rule {
            pattern,
            template,
            dimensions: crate::name_table::NameTable::new(),
        };
        let derived = Transformer {
            source: None,
            rules: vec![rule(
                RulePattern::List(
                    vec![(
                        RulePattern::Vector(vec![(RulePattern::Literal(leaf(7)), false)]),
                        false,
                    )],
                    Some(Box::new(RulePattern::Literal(leaf(8)))),
                ),
                leaf(9),
            )],
            getter: Some(rule(RulePattern::Any, leaf(10))),
            setter: Some(rule(RulePattern::Literal(leaf(11)), leaf(12))),
            enumeration: None,
            definitions: crate::name_table::NameTable::new(),
            definition_references: crate::name_table::NameTable::new(),
            definition_context: Arc::new(SyntaxContext::default()),
            ellipsis: vec![],
            procedure: None,
        };
        let record = crate::compiler::RecordSetup {
            source: None,
            name: "r".into(),
            rtd: "t".into(),
            rcd: "c".into(),
            type_expression: leaf(3),
            constructor_expression: leaf(4),
            initializer_records: vec![],
        };
        let root = Arc::new(Datum::List(
            vec![
                Datum::SyntaxPlan(Arc::new(Plan::Pattern {
                    pattern: Pattern::List(
                        vec![(Pattern::Literal(wrapped(leaf(0))), false)],
                        Some(Box::new(Pattern::Literal(wrapped(leaf(1))))),
                    ),
                    variables: vec![],
                })),
                Datum::PatternBody(Arc::new(crate::compiler::syntax_case::Body {
                    variables: vec![],
                    expression: leaf(2),
                })),
                Datum::RecordSetup(Arc::new(record)),
                Datum::SyntaxPlan(Arc::new(Plan::Template(Template::List(
                    vec![(Template::Constant(wrapped(leaf(5))), 0)],
                    Some(Box::new(Template::Constant(wrapped(leaf(6))))),
                    None,
                )))),
                Datum::SyntaxPlan(Arc::new(Plan::Derived(Arc::new(derived)))),
            ],
            Some(Box::new(leaf(13))),
            None,
        ));
        let expected: Vec<_> = (0..14).map(Value::Object).collect();
        let mut synchronous = Vec::new();
        root.trace_roots(&mut synchronous, &mut RootScan::new(None))
            .unwrap();
        assert_eq!(synchronous, expected);
        assert_eq!(drain(Source::Datum(root)).0, expected);
    }

    #[test]
    fn deep_tree_resumes_without_replaying_the_path_or_using_the_host_stack() {
        let depth = 4096;
        let mut datum = leaf(42);
        for _ in 0..depth {
            datum = Datum::Vector(vec![datum], None);
        }
        let root = Arc::new(datum);
        let (roots, visits, pages) = drain(Source::Datum(root.clone()));
        assert_eq!(roots, [Value::Object(42)]);
        assert_eq!(visits, depth * 3 + 1);
        assert_eq!(pages, visits.div_ceil(64));
        // Destruction is a separate boundary; the fixture drains its deep tree
        // iteratively so this test measures tracing, not the existing destructor.
        let mut datum = Arc::try_unwrap(root).unwrap();
        while let Datum::Vector(mut items, _) = datum {
            datum = items.pop().unwrap();
        }
    }

    struct FailingSink {
        count: usize,
        fail_at: usize,
        cancel: Option<Cancellation>,
    }
    impl TraceSink<Value> for FailingSink {
        fn push(&mut self, _: Value) {
            self.count += 1;
            if let Some(token) = &self.cancel {
                token.cancel();
            }
        }
        fn check(&self) -> Result<()> {
            if self.count >= self.fail_at {
                Err(Error::allocation_failed("test sink refused"))
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn failed_or_cancelled_syntax_cursor_cannot_resume_and_fresh_scan_recovers() {
        let root = Arc::new(Datum::Vector((0..8192).map(leaf).collect(), None));
        for (fail_at, cancelled, expected) in [
            (0, false, ErrorKind::Resource),
            (3, false, ErrorKind::Resource),
            (usize::MAX, true, ErrorKind::Cancelled),
        ] {
            let token = Cancellation::default();
            let mut sink = FailingSink {
                count: 0,
                fail_at,
                cancel: cancelled.then(|| token.clone()),
            };
            let mut cursor = OwnedRoots::new(Source::Datum(root.clone())).unwrap();
            assert_eq!(
                cursor.advance(&mut sink, Some(&token)).unwrap_err().kind,
                expected
            );
            if cancelled {
                assert!((1..=64).contains(&sink.count));
            } else {
                assert_eq!(sink.count, fail_at);
            }
            let count = sink.count;
            assert_eq!(
                cursor.advance(&mut sink, None).unwrap_err().kind,
                ErrorKind::State
            );
            assert_eq!(sink.count, count);
        }
        assert_eq!(
            drain(Source::Datum(root)).0,
            (0..8192).map(Value::Object).collect::<Vec<_>>()
        );
    }

    #[test]
    fn suspended_syntax_cursor_is_send_and_does_not_hold_the_heap() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<OwnedRoots>();
        let code: Instructions = vec![Op::SyntaxPlan(Box::new(Plan::Template(
            Template::Constant(wrapped(Datum::Vector((0..8192).map(leaf).collect(), None))),
        )))]
        .into();
        let mut cursor = OwnedRoots::new(Source::Code(code.clone(), 0)).unwrap();
        let mut roots = Vec::new();
        assert!(!cursor.advance(&mut roots, None).unwrap());
        drop(code);
        // Moving the cursor changes neither the pinned traversal nor its owner.
        let mut moved = Box::new(cursor);
        while !moved.advance(&mut roots, None).unwrap() {}
        assert_eq!(roots, (0..8192).map(Value::Object).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod syntax_retirement_tests {
    use super::*;
    use crate::gc_work::Worklist;
    use crate::syntax::{Context as SyntaxContext, Wrapped};
    use alloc::vec;
    fn source(kind: usize, marker: &Arc<str>) -> Source {
        let mut datum = Datum::Vector(
            (0..4096)
                .map(|_| Datum::Embedded(Value::Symbol(marker.clone().into())))
                .collect(),
            None,
        );
        for _ in 0..16 {
            datum = Datum::List(vec![], Some(Box::new(datum)), None);
        }
        let datum = Arc::new(datum);
        if kind == 0 {
            return Source::Datum(datum);
        }
        let plan = Plan::Template(Template::Constant(Box::new(Wrapped {
            datum,
            context: Arc::new(SyntaxContext::default()),
        })));
        if kind == 1 {
            Source::Plan(Arc::new(plan))
        } else {
            Source::Code(vec![Op::SyntaxPlan(Box::new(plan)), Op::Return].into(), 0)
        }
    }
    struct Reject {
        count: usize,
    }
    impl TraceSink<Value> for Reject {
        fn push(&mut self, _: Value) {
            self.count += 1;
        }
        fn check(&self) -> Result<()> {
            if self.count >= 3 {
                Err(Error::try_message(ErrorKind::Resource, "fixture rejection"))
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn syntax_retirement_all_sources_and_cursor_states_preserve_the_last_owner() {
        for kind in 0..3 {
            for state in 0..5 {
                let marker = Arc::<str>::from("cursor-last-owner");
                let mut cursor = OwnedRoots::new(source(kind, &marker)).unwrap();
                let mut out = Worklist::new();
                match state {
                    0 => {}
                    1 => {
                        assert!(!cursor.advance(&mut out, None).unwrap());
                    }
                    2 => {
                        let token = Cancellation::try_new().unwrap();
                        token.cancel();
                        assert_eq!(
                            cursor.advance(&mut out, Some(&token)).unwrap_err().kind,
                            ErrorKind::Cancelled
                        );
                    }
                    3 => {
                        let mut sink = Reject { count: 0 };
                        let mut failed = false;
                        for _ in 0..1000 {
                            if cursor.advance(&mut sink, None).is_err() {
                                failed = true;
                                break;
                            }
                        }
                        assert!(failed);
                    }
                    _ => {
                        let mut done = false;
                        for _ in 0..1000 {
                            if cursor.advance(&mut out, None).unwrap() {
                                done = true;
                                break;
                            }
                        }
                        assert!(done);
                    }
                }
                drop(out);
                assert!(Arc::strong_count(&marker) >= 4097);
                assert!(!cursor.retire_slice(0).unwrap());
                assert_eq!(Arc::strong_count(&marker), 4097);
                assert_eq!(
                    cursor.advance(&mut Vec::new(), None).unwrap_err().kind,
                    ErrorKind::State
                );
                assert_eq!(
                    cursor.retire_slice(0).unwrap_err().kind,
                    ErrorKind::Resource
                );
                let mut done = false;
                for _ in 0..10000 {
                    let before = Arc::strong_count(&marker);
                    let end = cursor.retire_slice(usize::MAX).unwrap();
                    assert!(before - Arc::strong_count(&marker) <= 64);
                    if end {
                        done = true;
                        break;
                    }
                }
                assert!(done);
                assert_eq!(cursor.retirement_workspace_bytes(), 0);
                assert_eq!(Arc::strong_count(&marker), 1);
            }
        }
    }
    #[test]
    fn syntax_retirement_shared_source_is_left_intact_and_cursor_drop_is_safe() {
        for kind in 0..3 {
            for partial in [false, true] {
                let marker = Arc::<str>::from("cursor-shared-owner");
                let source = source(kind, &marker);
                let shared = match &source {
                    Source::Datum(v) => Source::Datum(v.clone()),
                    Source::Plan(v) => Source::Plan(v.clone()),
                    Source::Code(v, i) => Source::Code(v.clone(), *i),
                };
                let mut cursor = OwnedRoots::new(source).unwrap();
                if partial {
                    assert!(!cursor.retire_slice(usize::MAX).unwrap());
                    cursor.retire_slice(usize::MAX).unwrap();
                }
                drop(cursor);
                assert_eq!(Arc::strong_count(&marker), 4097);
                drop(shared.retire());
                assert_eq!(Arc::strong_count(&marker), 1);
            }
        }
    }
}
