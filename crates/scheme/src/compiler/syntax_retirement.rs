//! One ownership walker for syntax slots, code operands and withdrawn GC sources.
use super::{Pattern as RulePattern, Rule, Transformer};
use crate::compiler::{
    Datum, Instructions, Op, RecordSetup, ReferenceBoundary, record_scope::RecordScope,
    syntax_case::Body,
};
use crate::source_retirement::RetiredSource;
use crate::syntax::{Context, Pattern, Plan, Template, Wrapped};
use crate::{Datum as RuntimeDatum, Error, ErrorKind, Result};
use alloc::{boxed::Box, string::String, vec::Vec};
use fallible_collections::FallibleBox;
use triomphe::{Arc, UniqueArc};

enum Task {
    Empty,
    Datum(Datum),
    SharedDatum(Arc<Datum>),
    Runtime(RuntimeDatum),
    Plan(Plan),
    SharedPlan(Arc<Plan>),
    Pattern(Pattern),
    Template(Template),
    Rule(Rule),
    RulePattern(RulePattern),
    // Reuse the existing allocation; uniqueness does not allocate or clone.
    Transformer(UniqueArc<Transformer>),
    SharedTransformer(Arc<Transformer>),
    Wrapped(Wrapped),
    SharedWrapped(Arc<Wrapped>),
    Context(Context),
    SharedContext(Arc<Context>),
    Boundary(ReferenceBoundary),
    SharedBoundary(Arc<ReferenceBoundary>),
    Record(UniqueArc<RecordSetup>),
    SharedRecord(Arc<RecordSetup>),
    RecordScope(RecordScope),
    Body(Body),
    SharedBody(Arc<Body>),
    Imports(crate::name_table::IntoEntries<crate::libraries::Binding>),
    SharedImports(crate::libraries::SharedImports),
    BigInts(Vec<num_bigint::BigInt>),
    SharedBigInts(Arc<Vec<num_bigint::BigInt>>),
    Code(Instructions),
    Ops(Vec<Op>),
    Op(Op),
    Groups(Vec<(Vec<String>, Option<String>)>),
    SharedGroups(Arc<Vec<(Vec<String>, Option<String>)>>),
    Strings(Vec<String>),
    Source(RetiredSource),
}
// Keep the result inline: obtaining a child must not allocate after detaching it.
struct Step {
    child: Option<Task>,
    done: bool,
}
impl Step {
    const PROGRESS: Self = Self {
        child: None,
        done: false,
    };
    const DONE: Self = Self {
        child: None,
        done: true,
    };
    fn child(child: Task) -> Self {
        Self {
            child: Some(child),
            done: false,
        }
    }
}
fn empty_template() -> Template {
    Template::Variable {
        index: 0,
        axes: 0..0,
    }
}
fn empty_plan() -> Plan {
    Plan::Pattern {
        pattern: Pattern::Any,
        variables: Vec::new(),
    }
}
fn empty_datum(d: &Datum) -> bool {
    matches!(d, Datum::Unspecified)
}
fn empty_runtime(d: &RuntimeDatum) -> bool {
    matches!(d, RuntimeDatum::Unspecified)
}
fn location(span: &mut Option<crate::SourceSpan>) -> Option<Step> {
    span.take()
        .map(|span| Step::child(Task::Source(RetiredSource::new(span))))
}
fn datum_child(d: &mut Datum) -> Option<Step> {
    (!empty_datum(d)).then(|| Step::child(Task::Datum(core::mem::replace(d, Datum::Unspecified))))
}
fn runtime_child(d: &mut RuntimeDatum) -> Option<Step> {
    (!empty_runtime(d)).then(|| {
        Step::child(Task::Runtime(core::mem::replace(
            d,
            RuntimeDatum::Unspecified,
        )))
    })
}
impl Task {
    // The caller reserves one fixed link BEFORE extracting a child. No method
    // in this dispatch allocates, clones a subtree, or executes user code.
    fn step(&mut self) -> Step {
        match self {
            Self::Empty => Step::DONE,
            Self::SharedDatum(_) => self.step_shared_datum(),
            Self::SharedPlan(_) => self.step_shared_plan(),
            Self::SharedWrapped(_) => self.step_shared_wrapped(),
            Self::SharedTransformer(_) => self.step_shared_transformer(),
            Self::SharedContext(_) => self.step_shared_context(),
            Self::SharedBoundary(_) => self.step_shared_boundary(),
            Self::SharedRecord(_) => self.step_shared_record(),
            Self::SharedBody(_) => self.step_shared_body(),
            Self::SharedBigInts(_) => self.step_shared_big_ints(),
            Self::SharedGroups(_) => self.step_shared_groups(),
            Self::Datum(_) => self.step_datum(),
            Self::Runtime(_) => self.step_runtime(),
            Self::Plan(_) => self.step_plan(),
            Self::Pattern(_) => self.step_pattern(),
            Self::Template(_) => self.step_template(),
            Self::RulePattern(_) => self.step_rule_pattern(),
            Self::Rule(_) => self.step_rule(),
            Self::Transformer(_) => self.step_transformer(),
            Self::Wrapped(_) => self.step_wrapped(),
            Self::Context(_) => self.step_context(),
            Self::Boundary(_) => self.step_boundary(),
            Self::Record(_) => self.step_record(),
            Self::RecordScope(value) => {
                if value.retire_one() {
                    Step::DONE
                } else {
                    Step::PROGRESS
                }
            }
            Self::Body(_) => self.step_body(),
            Self::SharedImports(_) => self.step_shared_imports(),
            Self::Imports(items) => match items.next() {
                Some((_, value)) => match value.phases {
                    crate::libraries::Phases::Levels(v) => Step::child(Self::SharedBigInts(v)),
                    _ => Step::PROGRESS,
                },
                None => Step::DONE,
            },
            Self::BigInts(items) => {
                if items.pop().is_some() {
                    Step::PROGRESS
                } else {
                    Step::DONE
                }
            }
            Self::Strings(items) => {
                if items.pop().is_some() {
                    Step::PROGRESS
                } else {
                    Step::DONE
                }
            }
            Self::Groups(items) => items
                .pop()
                .map_or(Step::DONE, |(names, _)| Step::child(Self::Strings(names))),
            Self::Code(_) => self.step_code(),
            Self::Ops(items) => items
                .pop()
                .map_or(Step::DONE, |op| Step::child(Self::Op(op))),
            Self::Op(_) => self.step_op(),
            Self::Source(_) => unreachable!("source walker shares the outer step budget"),
        }
    }

    #[inline(never)]
    fn step_datum(&mut self) -> Step {
        let Self::Datum(datum) = self else {
            unreachable!()
        };
        match datum {
            Datum::List(items, tail, span) => {
                if let Some(step) = location(span) {
                    return step;
                }
                if let Some(tail) = tail.take() {
                    return Step::child(Self::Datum(*tail));
                }
                items
                    .pop()
                    .map_or(Step::DONE, |d| Step::child(Self::Datum(d)))
            }
            Datum::Vector(items, span) => {
                if let Some(step) = location(span) {
                    return step;
                }
                items
                    .pop()
                    .map_or(Step::DONE, |d| Step::child(Self::Datum(d)))
            }
            Datum::Boolean(_, span) | Datum::Symbol(_, span) => {
                location(span).unwrap_or(Step::DONE)
            }
            Datum::Literal(value, span) => location(span)
                .or_else(|| runtime_child(value))
                .unwrap_or(Step::DONE),
            Datum::Constant(value) => runtime_child(value).unwrap_or(Step::DONE),
            Datum::Identifier(id) => {
                if let Some(step) = location(&mut id.source) {
                    return step;
                }
                if let Some(reference) = id.reference.take() {
                    return Step::child(Self::SharedBoundary(reference));
                }
                Step::DONE
            }
            Datum::RecordSetup(_) | Datum::SyntaxPlan(_) | Datum::PatternBody(_) => {
                let child = match core::mem::replace(datum, Datum::Unspecified) {
                    Datum::RecordSetup(v) => Self::SharedRecord(v),
                    Datum::SyntaxPlan(v) => Self::SharedPlan(v),
                    Datum::PatternBody(v) => Self::SharedBody(v),
                    _ => unreachable!(),
                };
                Step::child(child)
            }
            Datum::Unspecified | Datum::Core(_) | Datum::Builtin(_) | Datum::Embedded(_) => {
                Step::DONE
            }
        }
    }
    #[inline(never)]
    fn step_runtime(&mut self) -> Step {
        let Self::Runtime(datum) = self else {
            unreachable!()
        };
        match datum {
            RuntimeDatum::List(items, tail) => {
                if let Some(tail) = tail.take() {
                    return Step::child(Self::Runtime(*tail));
                }
                items
                    .pop()
                    .map_or(Step::DONE, |d| Step::child(Self::Runtime(d)))
            }
            RuntimeDatum::Vector(items) => items
                .pop()
                .map_or(Step::DONE, |d| Step::child(Self::Runtime(d))),
            RuntimeDatum::Unspecified
            | RuntimeDatum::Boolean(_)
            | RuntimeDatum::Number(_)
            | RuntimeDatum::Character(_)
            | RuntimeDatum::String(_)
            | RuntimeDatum::Symbol(_)
            | RuntimeDatum::Bytevector(_) => Step::DONE,
        }
    }
    #[inline(never)]
    fn step_plan(&mut self) -> Step {
        let Self::Plan(plan) = self else {
            unreachable!()
        };
        match plan {
            Plan::Pattern { pattern, variables } => {
                if variables.pop().is_some() {
                    return Step::PROGRESS;
                }
                if matches!(pattern, Pattern::Any) {
                    Step::DONE
                } else {
                    Step::child(Self::Pattern(core::mem::replace(pattern, Pattern::Any)))
                }
            }
            Plan::Template(template) => {
                if matches!(template, Template::Variable { .. }) {
                    Step::DONE
                } else {
                    Step::child(Self::Template(core::mem::replace(
                        template,
                        empty_template(),
                    )))
                }
            }
            Plan::Derived(_) => {
                let Plan::Derived(value) = core::mem::replace(plan, empty_plan()) else {
                    unreachable!()
                };
                Step::child(Self::SharedTransformer(value))
            }
        }
    }
    #[inline(never)]
    fn step_pattern(&mut self) -> Step {
        let Self::Pattern(pattern) = self else {
            unreachable!()
        };
        match pattern {
            Pattern::List(items, tail) => {
                if let Some(tail) = tail.take() {
                    return Step::child(Self::Pattern(*tail));
                }
                items
                    .pop()
                    .map_or(Step::DONE, |(p, _)| Step::child(Self::Pattern(p)))
            }
            Pattern::Vector(items) => items
                .pop()
                .map_or(Step::DONE, |(p, _)| Step::child(Self::Pattern(p))),
            Pattern::Literal(_) => {
                let Pattern::Literal(value) = core::mem::replace(pattern, Pattern::Any) else {
                    unreachable!()
                };
                Step::child(Self::Wrapped(*value))
            }
            Pattern::Constant(value) => runtime_child(value).unwrap_or(Step::DONE),
            Pattern::Any | Pattern::Variable(_) => Step::DONE,
        }
    }
    #[inline(never)]
    fn step_template(&mut self) -> Step {
        let Self::Template(template) = self else {
            unreachable!()
        };
        match template {
            Template::List(items, tail, span) => {
                if let Some(step) = location(span) {
                    return step;
                }
                if let Some(tail) = tail.take() {
                    return Step::child(Self::Template(*tail));
                }
                items
                    .pop()
                    .map_or(Step::DONE, |(t, _)| Step::child(Self::Template(t)))
            }
            Template::Vector(items, span) => {
                if let Some(step) = location(span) {
                    return step;
                }
                items
                    .pop()
                    .map_or(Step::DONE, |(t, _)| Step::child(Self::Template(t)))
            }
            Template::Constant(_) => {
                let Template::Constant(value) = core::mem::replace(template, empty_template())
                else {
                    unreachable!()
                };
                Step::child(Self::Wrapped(*value))
            }
            Template::Variable { .. } => Step::DONE,
        }
    }
    #[inline(never)]
    fn step_rule_pattern(&mut self) -> Step {
        let Self::RulePattern(pattern) = self else {
            unreachable!()
        };
        match pattern {
            RulePattern::List(items, tail) => {
                if let Some(tail) = tail.take() {
                    return Step::child(Self::RulePattern(*tail));
                }
                items
                    .pop()
                    .map_or(Step::DONE, |(p, _)| Step::child(Self::RulePattern(p)))
            }
            RulePattern::Vector(items) => items
                .pop()
                .map_or(Step::DONE, |(p, _)| Step::child(Self::RulePattern(p))),
            RulePattern::Literal(value) => datum_child(value).unwrap_or(Step::DONE),
            RulePattern::Constant(value) => runtime_child(value).unwrap_or(Step::DONE),
            RulePattern::Any | RulePattern::Variable(_) => Step::DONE,
        }
    }
    #[inline(never)]
    fn step_rule(&mut self) -> Step {
        let Self::Rule(rule) = self else {
            unreachable!()
        };
        {
            if rule.dimensions.pop_last().is_some() {
                return Step::PROGRESS;
            }
            if let Some(step) = datum_child(&mut rule.template) {
                return step;
            }
            if matches!(rule.pattern, RulePattern::Any) {
                Step::DONE
            } else {
                Step::child(Self::RulePattern(core::mem::replace(
                    &mut rule.pattern,
                    RulePattern::Any,
                )))
            }
        }
    }
    #[inline(never)]
    fn step_transformer(&mut self) -> Step {
        let Self::Transformer(value) = self else {
            unreachable!()
        };
        {
            if let Some(step) = location(&mut value.source) {
                return step;
            }
            if let Some(rule) = value
                .rules
                .pop()
                .or_else(|| value.getter.take())
                .or_else(|| value.setter.take())
            {
                return Step::child(Self::Rule(rule));
            }
            if let Some((names, _)) = &mut value.enumeration {
                if names.pop().is_some() {
                    return Step::PROGRESS;
                }
            }
            if value.definitions.pop_last().is_some()
                || value.definition_references.pop_last().is_some()
                || value.ellipsis.pop().is_some()
            {
                return Step::PROGRESS;
            }
            let Self::Transformer(value) = core::mem::replace(self, Self::Empty) else {
                unreachable!()
            };
            *self = Self::SharedContext(UniqueArc::into_inner(value).definition_context);
            Step::PROGRESS
        }
    }
    #[inline(never)]
    fn step_wrapped(&mut self) -> Step {
        {
            let Self::Wrapped(value) = core::mem::replace(self, Self::Empty) else {
                unreachable!()
            };
            *self = Self::SharedDatum(value.datum);
            Step::child(Self::SharedContext(value.context))
        }
    }
    #[inline(never)]
    fn step_context(&mut self) -> Step {
        let Self::Context(context) = self else {
            unreachable!()
        };
        {
            if let Some(imports) = context.imports.take() {
                return Step::child(Self::SharedImports(imports));
            }
            if context.bindings.pop_first().is_some()
                || context.local_slots.pop_first().is_some()
                || context.records.pop_first().is_some()
                || context.definition_references.pop_first().is_some()
            {
                Step::PROGRESS
            } else {
                Step::DONE
            }
        }
    }
    #[inline(never)]
    fn step_boundary(&mut self) -> Step {
        let Self::Boundary(value) = self else {
            unreachable!()
        };
        {
            if value.runtime.pop_first().is_some()
                || value.macros.pop_first().is_some()
                || value.records.pop_first().is_some()
            {
                return Step::PROGRESS;
            }
            let Self::Boundary(value) = core::mem::replace(self, Self::Empty) else {
                unreachable!()
            };
            *self = Self::SharedContext(value.context);
            Step::PROGRESS
        }
    }
    #[inline(never)]
    fn step_record(&mut self) -> Step {
        let Self::Record(value) = self else {
            unreachable!()
        };
        {
            if let Some(step) = location(&mut value.source)
                .or_else(|| datum_child(&mut value.type_expression))
                .or_else(|| datum_child(&mut value.constructor_expression))
            {
                return step;
            }
            value
                .initializer_records
                .pop()
                .map_or(Step::DONE, |v| Step::child(Self::RecordScope(v)))
        }
    }
    #[inline(never)]
    fn step_body(&mut self) -> Step {
        let Self::Body(value) = self else {
            unreachable!()
        };
        {
            if value.variables.pop().is_some() {
                Step::PROGRESS
            } else {
                datum_child(&mut value.expression).unwrap_or(Step::DONE)
            }
        }
    }
    #[inline(never)]
    fn step_shared_imports(&mut self) -> Step {
        {
            let Self::SharedImports(value) = core::mem::replace(self, Self::Empty) else {
                unreachable!()
            };
            if let Some(value) = Arc::into_unique(value) {
                let value = UniqueArc::into_inner(value);
                *self = Self::Imports(value.into_iter());
            }
            Step::PROGRESS
        }
    }
    #[inline(never)]
    fn step_code(&mut self) -> Step {
        {
            let Self::Code(value) = core::mem::replace(self, Self::Empty) else {
                unreachable!()
            };
            *self = Self::Ops(value.into_unique_ops());
            Step::PROGRESS
        }
    }
    #[inline(never)]
    fn step_op(&mut self) -> Step {
        let Self::Op(op) = self else { unreachable!() };
        match op {
            Op::Constant(value) => runtime_child(value).unwrap_or(Step::DONE),
            Op::CaseMatch(items) => items
                .pop()
                .map_or(Step::DONE, |v| Step::child(Self::Runtime(v))),
            Op::SyntaxPlan(_) | Op::BindValues { .. } => {
                let child = match core::mem::replace(op, Op::Return) {
                    Op::SyntaxPlan(value) => Self::Plan(*value),
                    Op::BindValues { groups, .. } => Self::SharedGroups(groups),
                    _ => unreachable!(),
                };
                Step::child(child)
            }
            Op::NativeHost(_)
            | Op::Builtin(_)
            | Op::InvokeLibrary { .. }
            | Op::Load(_)
            | Op::LoadLocal(_, _)
            | Op::Standard(_)
            | Op::Declare(_)
            | Op::Define(_)
            | Op::Initialize(_)
            | Op::Set(_)
            | Op::SetLocal(_, _)
            | Op::Pop
            | Op::Dup
            | Op::Swap
            | Op::CaseLambda(_)
            | Op::Jump(_)
            | Op::JumpFalse(_)
            | Op::Closure(_)
            | Op::Call(..)
            | Op::Return => Step::DONE,
        }
    }
    #[inline(never)]
    fn step_shared_datum(&mut self) -> Step {
        let Self::SharedDatum(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Datum(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_plan(&mut self) -> Step {
        let Self::SharedPlan(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Plan(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_wrapped(&mut self) -> Step {
        let Self::SharedWrapped(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Wrapped(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_transformer(&mut self) -> Step {
        let Self::SharedTransformer(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(value) = Arc::into_unique(value) {
            *self = Self::Transformer(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_context(&mut self) -> Step {
        let Self::SharedContext(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Context(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_boundary(&mut self) -> Step {
        let Self::SharedBoundary(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Boundary(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_record(&mut self) -> Step {
        let Self::SharedRecord(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(value) = Arc::into_unique(value) {
            *self = Self::Record(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_body(&mut self) -> Step {
        let Self::SharedBody(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Body(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_big_ints(&mut self) -> Step {
        let Self::SharedBigInts(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(value) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(value);
            *self = Self::BigInts(value);
        }
        Step::PROGRESS
    }
    #[inline(never)]
    fn step_shared_groups(&mut self) -> Step {
        let Self::SharedGroups(value) = core::mem::replace(self, Self::Empty) else {
            unreachable!()
        };
        if let Some(last) = Arc::into_unique(value) {
            let value = UniqueArc::into_inner(last);
            *self = Self::Groups(value);
        }
        Step::PROGRESS
    }
}
struct Link {
    task: Option<Task>,
    next: Option<Box<Link>>,
}
pub(crate) struct RetiredSyntax {
    current: Option<Task>,
    pending: Option<Box<Link>>,
    spare: Option<Box<Link>>,
    bytes: usize,
}
impl RetiredSyntax {
    fn new(task: Task) -> Self {
        Self {
            current: Some(task),
            pending: None,
            spare: None,
            bytes: 0,
        }
    }
    pub(crate) fn shared_imports(value: crate::libraries::SharedImports) -> Self {
        Self::new(Task::SharedImports(value))
    }
    pub(crate) fn imports(value: crate::libraries::Imports) -> Self {
        Self::new(Task::Imports(value.into_iter()))
    }
    pub(crate) fn import_entries(
        value: crate::name_table::IntoEntries<crate::libraries::Binding>,
    ) -> Self {
        Self::new(Task::Imports(value))
    }
    pub(crate) fn runtime(value: RuntimeDatum) -> Self {
        Self::new(Task::Runtime(value))
    }
    pub(crate) fn datum(value: Arc<Datum>) -> Self {
        Self::new(Task::SharedDatum(value))
    }
    pub(crate) fn plan(value: Arc<Plan>) -> Self {
        Self::new(Task::SharedPlan(value))
    }
    pub(crate) fn wrapped(value: Arc<Wrapped>) -> Self {
        Self::new(Task::SharedWrapped(value))
    }
    pub(crate) fn code(value: Instructions) -> Self {
        Self::new(Task::Code(value))
    }
    pub(crate) fn op(value: Op) -> Self {
        Self::new(Task::Op(value))
    }
    pub(crate) fn location(value: crate::SourceSpan) -> Self {
        Self::new(Task::Source(RetiredSource::new(value)))
    }
    pub(crate) fn needs_op(op: &Op) -> bool {
        match op {
            Op::SyntaxPlan(_) => true,
            Op::Constant(RuntimeDatum::List(items, tail)) => !items.is_empty() || tail.is_some(),
            Op::Constant(RuntimeDatum::Vector(items)) | Op::CaseMatch(items) => !items.is_empty(),
            Op::BindValues { groups, .. } => !groups.is_empty(),
            _ => false,
        }
    }
    pub(crate) fn workspace_bytes(&self) -> usize {
        self.bytes
            + match &self.current {
                Some(Task::Source(source)) => source.workspace_bytes(),
                _ => 0,
            }
    }
    fn prepare(&mut self, limit: usize) -> Result<()> {
        if self.spare.is_none() {
            let size = core::mem::size_of::<Link>();
            if size > limit.saturating_sub(self.bytes) {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Syntax retirement workspace limit exceeded",
                ));
            }
            self.spare = Some(
                <Box<_> as FallibleBox<_>>::try_new(Link {
                    task: None,
                    next: None,
                })
                .map_err(|_| {
                    Error::allocation_failed("Syntax retirement stack allocation failed")
                })?,
            );
            self.bytes += size;
        }
        Ok(())
    }
    fn push(&mut self, task: Task) {
        let mut link = self.spare.take().expect("prepared syntax retirement link");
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
            if let Some(Task::Source(source)) = &mut self.current {
                if source.advance(1, limit.saturating_sub(self.bytes))? {
                    self.current = None;
                }
                continue;
            }
            self.prepare(limit)?;
            let step = self.current.as_mut().unwrap().step();
            if let Some(child) = step.child {
                let parent = self.current.replace(child).unwrap();
                self.push(parent);
            } else if step.done {
                self.current = None;
            }
        }
        Ok(self.current.is_none() && self.pending.is_none() && self.spare.is_none())
    }
}

// Emergency disposal has no heap allocations or recursion along a source tree.
// It may revisit ancestors. Flat metadata and balanced maps have bounded nesting;
// normal retirement above, rather than this fallback, provides cooperative work.
enum Cursor<'a> {
    Datum(&'a mut Datum),
    Runtime(&'a mut RuntimeDatum),
    Plan(&'a mut Plan),
    Pattern(&'a mut Pattern),
    Template(&'a mut Template),
    RulePattern(&'a mut RulePattern),
    Rule(&'a mut Rule),
    Transformer(&'a mut Transformer),
    Record(&'a mut RecordSetup),
    Body(&'a mut Body),
    Op(&'a mut Op),
    Ops(&'a mut Vec<Op>),
}
impl Cursor<'_> {
    fn again(&mut self) -> Cursor<'_> {
        match self {
            Self::Datum(v) => Cursor::Datum(v),
            Self::Runtime(v) => Cursor::Runtime(v),
            Self::Plan(v) => Cursor::Plan(v),
            Self::Pattern(v) => Cursor::Pattern(v),
            Self::Template(v) => Cursor::Template(v),
            Self::RulePattern(v) => Cursor::RulePattern(v),
            Self::Rule(v) => Cursor::Rule(v),
            Self::Transformer(v) => Cursor::Transformer(v),
            Self::Record(v) => Cursor::Record(v),
            Self::Body(v) => Cursor::Body(v),
            Self::Op(v) => Cursor::Op(v),
            Self::Ops(v) => Cursor::Ops(v),
        }
    }
    fn done(&mut self) -> bool {
        match self {
            Self::Datum(v) => empty_datum(v),
            Self::Runtime(v) => empty_runtime(v),
            Self::Plan(v) => {
                matches!(v, Plan::Pattern { pattern: Pattern::Any, variables } if variables.is_empty())
            }
            Self::Pattern(v) => matches!(v, Pattern::Any),
            Self::Template(v) => matches!(v, Template::Variable { .. }),
            Self::RulePattern(v) => matches!(v, RulePattern::Any),
            Self::Rule(v) => matches!(v.pattern, RulePattern::Any) && empty_datum(&v.template),
            Self::Transformer(v) => {
                v.source.is_none() && v.rules.is_empty() && v.getter.is_none() && v.setter.is_none()
            }
            Self::Record(v) => {
                v.source.is_none()
                    && empty_datum(&v.type_expression)
                    && empty_datum(&v.constructor_expression)
            }
            Self::Body(v) => empty_datum(&v.expression),
            Self::Op(v) => matches!(v, Op::Return),
            Self::Ops(v) => v.is_empty(),
        }
    }
}
fn clear_location(source: &mut Option<crate::SourceSpan>) {
    if let Some(span) = source.take() {
        drop(RetiredSource::new(span));
    }
}
// Release this edge and acquire its payload in a single reference-count operation.
// A surviving subtree goes back into its original allocation for iterative descent.
fn unfinished_owner<T>(owner: Arc<T>, done: impl FnOnce(&mut T) -> bool) -> Option<Arc<T>> {
    let mut last = Arc::into_unique(owner)?;
    if done(&mut last) {
        None
    } else {
        Some(last.shareable())
    }
}

fn unfinished_wrapped(mut wrapped: Box<Wrapped>) -> Option<Box<Wrapped>> {
    wrapped.datum = unfinished_owner(wrapped.datum, |datum| empty_datum(datum))?;
    Some(wrapped)
}

impl<'a> Cursor<'a> {
    // Inspect/mutate a leaf before lending out any child reference. Keeping
    // these phases separate makes every descent safe without raw pointers.
    fn finish_leaf(&mut self) -> bool {
        match self {
            Self::Datum(datum) => match datum {
                Datum::List(items, tail, span) => {
                    clear_location(span);
                    if let Some(value) = tail {
                        if empty_datum(value) {
                            tail.take();
                            true
                        } else {
                            false
                        }
                    } else if let Some(last) = items.last() {
                        if empty_datum(last) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **datum = Datum::Unspecified;
                        true
                    }
                }
                Datum::Vector(items, span) => {
                    clear_location(span);
                    if let Some(last) = items.last() {
                        if empty_datum(last) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **datum = Datum::Unspecified;
                        true
                    }
                }
                Datum::Literal(value, span) => {
                    clear_location(span);
                    if empty_runtime(value) {
                        **datum = Datum::Unspecified;
                        true
                    } else {
                        false
                    }
                }
                Datum::Constant(value) => {
                    if empty_runtime(value) {
                        **datum = Datum::Unspecified;
                        true
                    } else {
                        false
                    }
                }
                Datum::RecordSetup(_) | Datum::SyntaxPlan(_) | Datum::PatternBody(_) => {
                    let next = match core::mem::replace(*datum, Datum::Unspecified) {
                        Datum::RecordSetup(owner) => {
                            unfinished_owner(owner, |value| Cursor::Record(value).done())
                                .map(Datum::RecordSetup)
                        }
                        Datum::SyntaxPlan(owner) => {
                            unfinished_owner(owner, |value| Cursor::Plan(value).done())
                                .map(Datum::SyntaxPlan)
                        }
                        Datum::PatternBody(owner) => {
                            unfinished_owner(owner, |value| Cursor::Body(value).done())
                                .map(Datum::PatternBody)
                        }
                        _ => unreachable!(),
                    };
                    if let Some(next) = next {
                        **datum = next;
                        false
                    } else {
                        true
                    }
                }
                _ => {
                    match datum {
                        Datum::Boolean(_, s) | Datum::Symbol(_, s) => clear_location(s),
                        Datum::Identifier(v) => clear_location(&mut v.source),
                        _ => {}
                    }
                    **datum = Datum::Unspecified;
                    true
                }
            },
            Self::Runtime(datum) => match datum {
                RuntimeDatum::List(items, tail) => {
                    if let Some(value) = tail {
                        if empty_runtime(value) {
                            tail.take();
                            true
                        } else {
                            false
                        }
                    } else if let Some(last) = items.last() {
                        if empty_runtime(last) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **datum = RuntimeDatum::Unspecified;
                        true
                    }
                }
                RuntimeDatum::Vector(items) => {
                    if let Some(last) = items.last() {
                        if empty_runtime(last) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **datum = RuntimeDatum::Unspecified;
                        true
                    }
                }
                _ => {
                    **datum = RuntimeDatum::Unspecified;
                    true
                }
            },
            Self::Plan(plan) => {
                let done = match plan {
                    Plan::Pattern { pattern, .. } => matches!(pattern, Pattern::Any),
                    Plan::Template(value) => matches!(value, Template::Variable { .. }),
                    Plan::Derived(_) => {
                        let Plan::Derived(owner) = core::mem::replace(*plan, empty_plan()) else {
                            unreachable!()
                        };
                        if let Some(last) =
                            unfinished_owner(owner, |value| Cursor::Transformer(value).done())
                        {
                            **plan = Plan::Derived(last);
                            return false;
                        }
                        return true;
                    }
                };
                if done {
                    **plan = empty_plan();
                }
                done
            }
            Self::Pattern(pattern) => match pattern {
                Pattern::List(items, tail) => {
                    if let Some(value) = tail {
                        if matches!(**value, Pattern::Any) {
                            tail.take();
                            true
                        } else {
                            false
                        }
                    } else if let Some((last, _)) = items.last() {
                        if matches!(last, Pattern::Any) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **pattern = Pattern::Any;
                        true
                    }
                }
                Pattern::Vector(items) => {
                    if let Some((last, _)) = items.last() {
                        if matches!(last, Pattern::Any) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **pattern = Pattern::Any;
                        true
                    }
                }
                Pattern::Literal(_) => {
                    let Pattern::Literal(wrapped) = core::mem::replace(*pattern, Pattern::Any)
                    else {
                        unreachable!()
                    };
                    if let Some(wrapped) = unfinished_wrapped(wrapped) {
                        **pattern = Pattern::Literal(wrapped);
                        false
                    } else {
                        true
                    }
                }
                Pattern::Constant(value) if !empty_runtime(value) => false,
                _ => {
                    **pattern = Pattern::Any;
                    true
                }
            },
            Self::Template(template) => match template {
                Template::List(items, tail, source) => {
                    clear_location(source);
                    if let Some(value) = tail {
                        if matches!(**value, Template::Variable { .. }) {
                            tail.take();
                            true
                        } else {
                            false
                        }
                    } else if let Some((last, _)) = items.last() {
                        if matches!(last, Template::Variable { .. }) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **template = empty_template();
                        true
                    }
                }
                Template::Vector(items, source) => {
                    clear_location(source);
                    if let Some((last, _)) = items.last() {
                        if matches!(last, Template::Variable { .. }) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **template = empty_template();
                        true
                    }
                }
                Template::Constant(_) => {
                    let Template::Constant(wrapped) =
                        core::mem::replace(*template, empty_template())
                    else {
                        unreachable!()
                    };
                    if let Some(wrapped) = unfinished_wrapped(wrapped) {
                        **template = Template::Constant(wrapped);
                        false
                    } else {
                        true
                    }
                }
                Template::Variable { .. } => true,
            },
            Self::RulePattern(pattern) => match pattern {
                RulePattern::List(items, tail) => {
                    if let Some(value) = tail {
                        if matches!(**value, RulePattern::Any) {
                            tail.take();
                            true
                        } else {
                            false
                        }
                    } else if let Some((last, _)) = items.last() {
                        if matches!(last, RulePattern::Any) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **pattern = RulePattern::Any;
                        true
                    }
                }
                RulePattern::Vector(items) => {
                    if let Some((last, _)) = items.last() {
                        if matches!(last, RulePattern::Any) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **pattern = RulePattern::Any;
                        true
                    }
                }
                RulePattern::Literal(value) if !empty_datum(value) => false,
                RulePattern::Constant(value) if !empty_runtime(value) => false,
                _ => {
                    **pattern = RulePattern::Any;
                    true
                }
            },
            Self::Rule(value) => {
                matches!(value.pattern, RulePattern::Any) && empty_datum(&value.template)
            }
            Self::Transformer(value) => {
                if value.source.is_some() {
                    clear_location(&mut value.source);
                    return true;
                }
                if let Some(last) = value.rules.last_mut() {
                    if Cursor::Rule(last).done() {
                        value.rules.pop();
                        true
                    } else {
                        false
                    }
                } else if let Some(rule) = &mut value.getter {
                    if Cursor::Rule(rule).done() {
                        value.getter = None;
                        true
                    } else {
                        false
                    }
                } else if let Some(rule) = &mut value.setter {
                    if Cursor::Rule(rule).done() {
                        value.setter = None;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            }
            Self::Record(value) => {
                if value.source.is_some() {
                    clear_location(&mut value.source);
                    return true;
                }
                empty_datum(&value.type_expression) && empty_datum(&value.constructor_expression)
            }
            Self::Body(value) => empty_datum(&value.expression),
            Self::Ops(items) => {
                if let Some(last) = items.last() {
                    if matches!(last, Op::Return) {
                        items.pop();
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            }
            Self::Op(op) => match op {
                Op::Constant(value) if !empty_runtime(value) => false,
                Op::SyntaxPlan(plan) => {
                    if Cursor::Plan(plan).done() {
                        **op = Op::Return;
                        true
                    } else {
                        false
                    }
                }
                Op::CaseMatch(items) => {
                    if let Some(last) = items.last() {
                        if empty_runtime(last) {
                            items.pop();
                            true
                        } else {
                            false
                        }
                    } else {
                        **op = Op::Return;
                        true
                    }
                }
                _ => {
                    **op = Op::Return;
                    true
                }
            },
        }
    }
    fn child(self) -> Cursor<'a> {
        match self {
            Self::Datum(datum) => match datum {
                Datum::List(items, tail, _) => Self::Datum(if let Some(tail) = tail {
                    tail
                } else {
                    items.last_mut().unwrap()
                }),
                Datum::Vector(items, _) => Self::Datum(items.last_mut().unwrap()),
                Datum::Constant(value) | Datum::Literal(value, _) => Self::Runtime(value),
                Datum::RecordSetup(value) => Self::Record(Arc::get_mut(value).unwrap()),
                Datum::SyntaxPlan(value) => Self::Plan(Arc::get_mut(value).unwrap()),
                Datum::PatternBody(value) => Self::Body(Arc::get_mut(value).unwrap()),
                _ => unreachable!("only recursive datum descends"),
            },
            Self::Runtime(datum) => match datum {
                RuntimeDatum::List(items, tail) => Self::Runtime(if let Some(tail) = tail {
                    tail
                } else {
                    items.last_mut().unwrap()
                }),
                RuntimeDatum::Vector(items) => Self::Runtime(items.last_mut().unwrap()),
                _ => unreachable!("only recursive runtime data descends"),
            },
            Self::Plan(plan) => match plan {
                Plan::Pattern { pattern, .. } => Self::Pattern(pattern),
                Plan::Template(value) => Self::Template(value),
                Plan::Derived(value) => Self::Transformer(Arc::get_mut(value).unwrap()),
            },
            Self::Pattern(pattern) => match pattern {
                Pattern::List(items, tail) => Self::Pattern(if let Some(tail) = tail {
                    tail
                } else {
                    &mut items.last_mut().unwrap().0
                }),
                Pattern::Vector(items) => Self::Pattern(&mut items.last_mut().unwrap().0),
                Pattern::Literal(value) => {
                    Self::Datum(Arc::get_mut(&mut value.datum).expect("private syntax datum"))
                }
                Pattern::Constant(value) => Self::Runtime(value),
                _ => unreachable!("only recursive pattern descends"),
            },
            Self::Template(template) => match template {
                Template::List(items, tail, _) => Self::Template(if let Some(tail) = tail {
                    tail
                } else {
                    &mut items.last_mut().unwrap().0
                }),
                Template::Vector(items, _) => Self::Template(&mut items.last_mut().unwrap().0),
                Template::Constant(value) => {
                    Self::Datum(Arc::get_mut(&mut value.datum).expect("private syntax datum"))
                }
                _ => unreachable!("only recursive template descends"),
            },
            Self::RulePattern(pattern) => match pattern {
                RulePattern::List(items, tail) => Self::RulePattern(if let Some(tail) = tail {
                    tail
                } else {
                    &mut items.last_mut().unwrap().0
                }),
                RulePattern::Vector(items) => Self::RulePattern(&mut items.last_mut().unwrap().0),
                RulePattern::Literal(value) => Self::Datum(value),
                RulePattern::Constant(value) => Self::Runtime(value),
                _ => unreachable!("only recursive rule pattern descends"),
            },
            Self::Rule(value) => {
                if !matches!(value.pattern, RulePattern::Any) {
                    Self::RulePattern(&mut value.pattern)
                } else {
                    Self::Datum(&mut value.template)
                }
            }
            Self::Transformer(value) => {
                let rule = if let Some(last) = value.rules.last_mut() {
                    last
                } else if let Some(rule) = &mut value.getter {
                    rule
                } else {
                    value.setter.as_mut().unwrap()
                };
                Self::Rule(rule)
            }
            Self::Record(value) => {
                if !empty_datum(&value.type_expression) {
                    Self::Datum(&mut value.type_expression)
                } else {
                    Self::Datum(&mut value.constructor_expression)
                }
            }
            Self::Body(value) => Self::Datum(&mut value.expression),
            Self::Ops(items) => Self::Op(items.last_mut().unwrap()),
            Self::Op(op) => match op {
                Op::Constant(value) => Self::Runtime(value),
                Op::SyntaxPlan(plan) => Self::Plan(plan),
                Op::CaseMatch(items) => Self::Runtime(items.last_mut().unwrap()),
                _ => unreachable!("only recursive instruction descends"),
            },
        }
    }
}
fn prune(mut cursor: Cursor<'_>) {
    loop {
        if cursor.finish_leaf() {
            return;
        }
        cursor = cursor.child();
    }
}

fn clear(mut root: Cursor<'_>) {
    while !root.done() {
        prune(root.again());
    }
}
fn drop_task(mut task: Task) {
    macro_rules! clear_shared {
        ($value:expr, $cursor:ident) => {
            if let Some(mut value) = Arc::into_unique($value) {
                clear(Cursor::$cursor(&mut value));
            }
        };
    }
    match &mut task {
        Task::Datum(v) => clear(Cursor::Datum(v)),
        Task::Runtime(v) => clear(Cursor::Runtime(v)),
        Task::Plan(v) => clear(Cursor::Plan(v)),
        Task::Pattern(v) => clear(Cursor::Pattern(v)),
        Task::Template(v) => clear(Cursor::Template(v)),
        Task::RulePattern(v) => clear(Cursor::RulePattern(v)),
        Task::Rule(v) => clear(Cursor::Rule(v)),
        Task::Transformer(v) => clear(Cursor::Transformer(v)),
        Task::Record(v) => clear(Cursor::Record(v)),
        Task::Body(v) => clear(Cursor::Body(v)),
        Task::Ops(v) => clear(Cursor::Ops(v)),
        Task::Op(v) => clear(Cursor::Op(v)),
        _ => {}
    }
    match task {
        Task::SharedDatum(v) => clear_shared!(v, Datum),
        Task::SharedPlan(v) => clear_shared!(v, Plan),
        Task::Wrapped(v) => clear_shared!(v.datum, Datum),
        Task::SharedWrapped(v) => {
            if let Some(last) = Arc::into_unique(v) {
                clear_shared!(UniqueArc::into_inner(last).datum, Datum);
            }
        }
        Task::SharedTransformer(v) => clear_shared!(v, Transformer),
        Task::SharedRecord(v) => clear_shared!(v, Record),
        Task::SharedBody(v) => clear_shared!(v, Body),
        Task::Code(v) => clear(Cursor::Ops(&mut v.into_unique_ops())),
        _ => {} // remaining metadata has fixed/balanced nesting; Source owns its own Drop.
    }
}
impl Drop for RetiredSyntax {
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

#[cfg(any(test, feature = "test-support"))]
fn fixture(
    depth: usize,
    width: usize,
    symbol: &Arc<str>,
    revision: &crate::SourceRevision,
) -> Datum {
    use crate::compiler::{DefinitionReference, Identifier, IdentifierBinding};
    use crate::heap::Value;
    use alloc::{
        collections::{BTreeMap, BTreeSet},
        vec,
    };
    fn singleton<V>(value: V) -> crate::name_table::NameTable<V> {
        let mut table = crate::name_table::NameTable::new();
        table
            .try_set("x".into(), value, "retirement fixture")
            .unwrap();
        table
    }
    let leaf = || Datum::Embedded(Value::Symbol(symbol.clone().into()));
    let base_span = || crate::SourceSpan {
        name: crate::SourceName::from_static("syntax-retire"),
        source: Some(revision.clone()),
        start_byte: 0,
        end_byte: 0,
        line: 1,
        column: 1,
        origin: None,
        expansion: None,
    };
    let span = || crate::SourceSpan {
        origin: Some(Arc::new(base_span())),
        expansion: Some(Arc::new(crate::SourceExpansion {
            keyword: String::new(),
            invocation: base_span(),
            definition: base_span(),
        })),
        ..base_span()
    };
    let runtime = || {
        RuntimeDatum::List(
            vec![RuntimeDatum::Vector(vec![RuntimeDatum::Symbol(
                "nested".into(),
            )])],
            Some(Box::new(RuntimeDatum::Boolean(true))),
        )
    };
    let wrapped = || Wrapped {
        datum: Arc::new(leaf()),
        context: Arc::new(Context::default()),
    };
    let rule = || Rule {
        pattern: RulePattern::List(
            vec![
                (RulePattern::Literal(leaf()), false),
                (
                    RulePattern::Vector(vec![
                        (RulePattern::Constant(runtime()), false),
                        (RulePattern::Variable("x".into()), true),
                    ]),
                    false,
                ),
            ],
            Some(Box::new(RulePattern::Any)),
        ),
        template: leaf(),
        dimensions: singleton(0),
    };
    let context = Context {
        bindings: BTreeMap::from([("x".into(), IdentifierBinding::Runtime("x".into()))]),
        local_slots: BTreeSet::from(["x".into()]),
        records: BTreeMap::from([("r".into(), ("rtd".into(), "rcd".into()))]),
        definition_references: BTreeMap::from([(
            "x".into(),
            DefinitionReference {
                key: "x".into(),
                regions: vec![1, 2],
            },
        )]),
        ..Default::default()
    };
    let boundary = ReferenceBoundary {
        runtime: BTreeSet::from(["x".into()]),
        macros: BTreeSet::from([1]),
        records: BTreeSet::from([("a".into(), "b".into())]),
        context: Arc::new(context),
    };
    let mut scope = RecordScope::default();
    scope
        .set("r", "rtd", "rcd", &crate::Cancellation::default())
        .unwrap();
    let derived = Transformer {
        source: Some(span()),
        rules: vec![rule()],
        getter: Some(rule()),
        setter: Some(rule()),
        enumeration: Some((vec!["a".into(), "b".into()], Some("enum".into()))),
        definitions: singleton(IdentifierBinding::Syntax("x".into())),
        definition_references: singleton(DefinitionReference {
            key: "x".into(),
            regions: vec![1],
        }),
        definition_context: Arc::new(Context::default()),
        ellipsis: vec!["...".into()],
        procedure: Some(("macro".into(), false)),
    };
    let mut nodes = (0..width).map(|_| leaf()).collect::<Vec<_>>();
    nodes.extend([
        Datum::Boolean(true, Some(span())),
        Datum::Symbol("s".into(), Some(span())),
        Datum::Core("if"),
        Datum::Builtin("+"),
        Datum::Constant(runtime()),
        Datum::Literal(runtime(), Some(span())),
        Datum::Identifier(Box::new(Identifier {
            source: Some(span()),
            name: "x".into(),
            key: "x".into(),
            binding: IdentifierBinding::Runtime("x".into()),
            reference: Some(Arc::new(boundary)),
            definition: None,
        })),
        Datum::RecordSetup(Arc::new(RecordSetup {
            source: Some(span()),
            name: "r".into(),
            rtd: "rtd".into(),
            rcd: "rcd".into(),
            type_expression: leaf(),
            constructor_expression: leaf(),
            initializer_records: vec![scope],
        })),
        Datum::PatternBody(Arc::new(Body {
            variables: vec![("x".into(), 0)],
            expression: leaf(),
        })),
        Datum::SyntaxPlan(Arc::new(Plan::Pattern {
            pattern: Pattern::List(
                vec![
                    (Pattern::Literal(Box::new(wrapped())), false),
                    (
                        Pattern::Vector(vec![
                            (Pattern::Constant(runtime()), false),
                            (Pattern::Variable("p".into()), false),
                        ]),
                        false,
                    ),
                ],
                Some(Box::new(Pattern::Any)),
            ),
            variables: vec!["p".into()],
        })),
        Datum::SyntaxPlan(Arc::new(Plan::Template(Template::List(
            vec![(
                Template::Vector(
                    vec![(Template::Constant(Box::new(wrapped())), 0)],
                    Some(span()),
                ),
                0,
            )],
            Some(Box::new(Template::Variable {
                index: 0,
                axes: 0..1,
            })),
            Some(span()),
        )))),
        Datum::SyntaxPlan(Arc::new(Plan::Derived(Arc::new(derived)))),
    ]);
    let mut value = Datum::Vector(nodes, Some(span()));
    for _ in 0..depth {
        value = Datum::SyntaxPlan(Arc::new(Plan::Template(Template::Constant(Box::new(
            Wrapped {
                datum: Arc::new(Datum::List(
                    vec![leaf()],
                    Some(Box::new(value)),
                    Some(span()),
                )),
                context: Arc::new(Context::default()),
            },
        )))));
    }
    value
}

#[cfg(feature = "test-support")]
pub struct SyntaxRetirementProbe {
    retired: Option<RetiredSyntax>,
    source: Option<Arc<Datum>>,
    marker: Arc<str>,
    revision: crate::SourceRevision,
}
#[cfg(feature = "test-support")]
impl SyntaxRetirementProbe {
    pub fn new() -> Self {
        let marker = Arc::<str>::from("syntax-retirement-probe");
        let revision =
            crate::SourceRevision::try_new(crate::SourceIdentity::text("retire", "")).unwrap();
        let datum = fixture(8, 128, &marker, &revision);
        Self {
            retired: None,
            source: Some(Arc::new(datum)),
            marker,
            revision,
        }
    }
    /// Two independent pending disposals meet at the nested wrapped datum.
    pub fn shared_pair() -> (Self, Self) {
        let marker = Arc::<str>::from("shared-syntax-retirement");
        let revision =
            crate::SourceRevision::try_new(crate::SourceIdentity::text("shared", "")).unwrap();
        let datum = Arc::new(fixture(192, 257, &marker, &revision));
        let probe = |template| {
            let wrapped = Box::new(Wrapped {
                datum: datum.clone(),
                context: Arc::new(Context::default()),
            });
            let plan = if template {
                Plan::Template(Template::Constant(wrapped))
            } else {
                Plan::Pattern {
                    pattern: Pattern::Literal(wrapped),
                    variables: Vec::new(),
                }
            };
            Self {
                retired: Some(RetiredSyntax::new(Task::Plan(plan))),
                source: None,
                marker: marker.clone(),
                revision: revision.clone(),
            }
        };
        (probe(false), probe(true))
    }

    pub fn start(&mut self) {
        if let Some(source) = self.source.take() {
            self.retired = Some(RetiredSyntax::datum(source));
        }
    }
    pub fn witnesses(&self) -> (Arc<str>, crate::SourceRevision) {
        (self.marker.clone(), self.revision.clone())
    }
    pub fn step(&mut self) -> Result<bool> {
        self.retired.as_mut().unwrap().advance(64, usize::MAX)
    }
    pub fn references(&self) -> (usize, usize) {
        (
            Arc::strong_count(&self.marker),
            self.revision.strong_count(),
        )
    }
    pub fn workspace_bytes(&self) -> usize {
        self.retired
            .as_ref()
            .map_or(0, RetiredSyntax::workspace_bytes)
    }
}
#[cfg(feature = "test-support")]
impl Drop for SyntaxRetirementProbe {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            drop(RetiredSyntax::datum(source));
        }
    }
}
#[cfg(feature = "test-support")]
impl Default for SyntaxRetirementProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod syntax_retirement_tests {
    use super::*;
    use crate::{SourceIdentity, SourceRevision};
    use alloc::{collections::BTreeMap, vec};
    fn data() -> (Arc<str>, SourceRevision) {
        (
            Arc::<str>::from("syntax-retirement"),
            SourceRevision::try_new(SourceIdentity::text("retire", "")).unwrap(),
        )
    }
    fn drain(retired: &mut RetiredSyntax) -> usize {
        for n in 1..100000 {
            if retired.advance(1, usize::MAX).unwrap() {
                assert_eq!(retired.workspace_bytes(), 0);
                return n;
            }
        }
        panic!("syntax retirement did not finish")
    }
    #[test]
    fn syntax_retirement_all_tree_families_release_once_with_linear_steps() {
        let (marker, revision) = data();
        let mut retired = RetiredSyntax::datum(Arc::new(fixture(128, 4096, &marker, &revision)));
        let mut n = 0;
        loop {
            let a = Arc::strong_count(&marker);
            let b = revision.strong_count();
            let done = retired.advance(1, usize::MAX).unwrap();
            assert!(a - Arc::strong_count(&marker) <= 1);
            assert!(b - revision.strong_count() <= 1);
            n += 1;
            assert!(n < 50000);
            if done {
                break;
            }
        }
        assert_eq!(Arc::strong_count(&marker), 1);
        assert_eq!(revision.strong_count(), 1);
        assert_eq!(retired.workspace_bytes(), 0);
    }
    #[test]
    fn syntax_retirement_shared_owners_and_partial_workspace_refusal_are_preserved() {
        let (marker, revision) = data();
        let shared = Arc::new(fixture(16, 128, &marker, &revision));
        let a = Arc::strong_count(&marker);
        let b = revision.strong_count();
        let mut retired = RetiredSyntax::datum(shared.clone());
        drain(&mut retired);
        assert_eq!(Arc::strong_count(&marker), a);
        assert_eq!(revision.strong_count(), b);
        let mut retired = RetiredSyntax::datum(shared);
        assert_eq!(retired.advance(1, 0).unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(Arc::strong_count(&marker), a);
        let limit = 3 * core::mem::size_of::<Link>();
        assert_eq!(
            retired.advance(4096, limit).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert!(retired.workspace_bytes() > 0 && retired.workspace_bytes() <= limit);
        drain(&mut retired);
        assert_eq!(Arc::strong_count(&marker), 1);
        assert_eq!(revision.strong_count(), 1);
    }
    #[test]
    fn syntax_retirement_every_intermediate_drop_keeps_all_ownership() {
        for steps in 0..160 {
            let (marker, revision) = data();
            let mut retired = RetiredSyntax::datum(Arc::new(fixture(3, 32, &marker, &revision)));
            retired.advance(steps, usize::MAX).unwrap();
            drop(retired);
            assert_eq!(Arc::strong_count(&marker), 1, "step {steps}");
            assert_eq!(revision.strong_count(), 1, "step {steps}");
        }
    }
    #[test]
    fn shared_owners_binding_groups_stay_paged_after_another_owner_releases() {
        let groups = Arc::new(vec![(vec!["binding".into(); 256], None)]);
        let op = Op::BindValues {
            function: 0,
            groups: groups.clone(),
            tail: false,
        };
        // Code GC selects a retirement path before the other owner releases its edge.
        let paged = RetiredSyntax::needs_op(&op);
        drop(groups);
        assert!(paged);
        let mut retired = RetiredSyntax::op(op);
        assert!(drain(&mut retired) > 256);
    }

    #[test]
    fn syntax_retirement_wide_metadata_and_unique_binding_groups_are_paged() {
        let imports = (0..512)
            .map(|i| {
                (
                    alloc::format!("i{i}"),
                    crate::libraries::Binding {
                        canonical: "x".into(),
                        syntax: false,
                        phases: crate::libraries::Phases::Levels(Arc::new(vec![
                            1.into(),
                            2.into(),
                            3.into(),
                        ])),
                    },
                )
            })
            .collect();
        let context = Context {
            imports: Some(Arc::new(imports)),
            bindings: (0..512)
                .map(|i| {
                    (
                        alloc::format!("b{i}"),
                        crate::compiler::IdentifierBinding::Runtime("x".into()),
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            ..Default::default()
        };
        let mut retired = RetiredSyntax::new(Task::Context(context));
        assert!(drain(&mut retired) > 1024);
        let groups = Arc::new(
            (0..512)
                .map(|_| (vec!["a".into(); 16], Some("rest".into())))
                .collect(),
        );
        let op = Op::BindValues {
            function: 0,
            groups,
            tail: false,
        };
        assert!(RetiredSyntax::needs_op(&op));
        let mut retired = RetiredSyntax::op(op);
        assert!(drain(&mut retired) > 512 * 16);
    }
    #[cfg(feature = "std")]
    #[test]
    fn syntax_retirement_deep_mixed_and_runtime_trees_drop_on_small_stack() {
        std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(|| {
                for steps in [0, 256, 4096] {
                    let (marker, revision) = data();
                    let mut retired =
                        RetiredSyntax::datum(Arc::new(fixture(1024, 16, &marker, &revision)));
                    retired.advance(steps, usize::MAX).unwrap();
                    drop(retired);
                    assert_eq!(Arc::strong_count(&marker), 1);
                    assert_eq!(revision.strong_count(), 1);
                    let mut datum = RuntimeDatum::Symbol("deep".into());
                    for _ in 0..4096 {
                        datum = RuntimeDatum::List(
                            vec![],
                            Some(Box::new(RuntimeDatum::Vector(vec![datum]))),
                        );
                    }
                    let mut retired = RetiredSyntax::op(Op::Constant(datum));
                    retired.advance(steps, usize::MAX).unwrap();
                    drop(retired);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
