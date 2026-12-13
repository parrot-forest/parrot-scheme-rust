use super::*;

#[cfg(test)]
mod syntax_subtree_copy_tests {
    use super::*;

    fn limit(vm: &mut Vm, work_units: u64) {
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                work_units,
                ..Default::default()
            })
            .unwrap(),
        ));
    }

    #[test]
    fn extracting_a_child_accounts_for_copy_work_and_keeps_its_context() {
        let mut vm = Vm::default();
        let parent = Wrapped {
            datum: Datum::Unspecified.into(),
            context: triomphe::Arc::new(Context::default()),
        };
        let d = Datum::Literal(crate::Datum::Bytevector(vec![42; 8192]), None);
        let live = vm.heap.live;
        limit(&mut vm, 8);
        assert!(matches!(child(&mut vm, &d, &parent), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
        limit(&mut vm, 100000);
        let v = child(&mut vm, &d, &parent).unwrap();
        let Object::Syntax(s) = vm.heap.get(&v).unwrap() else {
            panic!("expected syntax")
        };
        assert!(triomphe::Arc::ptr_eq(&s.context, &parent.context));
        assert!(
            matches!(s.datum.as_ref(), Datum::Literal(crate::Datum::Bytevector(b), _) if b.len() == 8192 && b.iter().all(|v| *v == 42))
        );
    }

    #[test]
    fn checking_a_wrapped_list_spine_does_not_allocate_its_elements() {
        let mut vm = Vm::default();
        let parent = triomphe::Arc::new(Wrapped {
            datum: Datum::List(
                vec![Datum::Literal(
                    crate::Datum::Bytevector(vec![42; 8192]),
                    None,
                )],
                None,
                None,
            )
            .into(),
            context: triomphe::Arc::new(Context::default()),
        });
        let cursor = Cursor::Wrapped(parent, 0);
        let live = vm.heap.live;
        limit(&mut vm, 8);
        assert!(cursor.check_list_input(&mut vm, 0).unwrap());
        assert_eq!(vm.heap.live, live);
        // 真正捕获 car 时仍须为复制的数据计费。
        assert!(matches!(cursor.uncons(&mut vm, 0), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
    }

    #[test]
    fn materializing_a_suffix_charges_only_its_retained_elements_and_tail() {
        let mut vm = Vm::default();
        let parent = triomphe::Arc::new(Wrapped {
            datum: (Datum::List(
                vec![
                    Datum::Symbol("p".repeat(65536), None),
                    Datum::Boolean(true, None),
                ],
                Some(Box::new(Datum::Symbol("t".repeat(2048), None))),
                None,
            ))
            .into(),
            context: triomphe::Arc::new(Context::default()),
        });
        let rest = Cursor::Wrapped(parent.clone(), 1);
        let live = vm.heap.live;
        limit(&mut vm, 10);
        assert!(matches!(rest.materialize(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
        limit(&mut vm, 4096);
        let out = rest.materialize(&mut vm).unwrap();
        let Object::Syntax(s) = vm.heap.get(&out).unwrap() else {
            panic!("expected syntax")
        };
        assert!(triomphe::Arc::ptr_eq(&s.context, &parent.context));
        assert!(
            matches!(s.datum.as_ref(), Datum::List(xs, Some(t),_) if matches!(xs.as_slice(), [Datum::Boolean(true, None)]) && matches!(t.as_ref(), Datum::Symbol(name,_) if name.len()==2048))
        );
    }
}

#[cfg(test)]
mod template_render_tests {
    use super::*;
    use crate::{ResourceLimits, resources::ResourceBudget};

    fn budget(vm: &mut Vm, bytes: u64, work: u64) {
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: bytes,
                work_units: work,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap(),
        ));
    }

    fn repeated(vm: &mut Vm, values: Vec<Value>) -> Result<Value> {
        let pattern = Template::Variable {
            index: 0,
            axes: 0..1,
        };
        let template = Template::Vector(vec![(pattern, 1)], None);
        let plan = vm
            .heap
            .alloc(Object::SyntaxPlan(triomphe::Arc::new(Plan::Template(
                template,
            ))))?;
        let list = vm.list(&values, Value::Nil, true)?;
        budget(vm, 131072, 8192);
        let Action::Return(output) = call(vm, "%syntax-render", vec![plan, list])? else {
            panic!("expected template value")
        };
        Ok(output[0].clone())
    }

    #[test]
    fn wide_repetition_fits_a_linear_workspace_and_work_budget() {
        let mut previous: Option<crate::ResourceUsage> = None;
        for width in [64, 128, 256] {
            let mut vm = Vm::default();
            let input: Vec<_> = (0..width)
                .map(|i| Value::Character(char::from_u32(i).unwrap()))
                .collect();
            let output = repeated(&mut vm, input.clone()).unwrap();
            let Object::Vector(actual, _) = vm.heap.get(&output).unwrap() else {
                unreachable!()
            };
            assert_eq!(actual, &input);
            let usage = vm.resources();
            if let Some(last) = previous {
                assert!(
                    last.work_units < usage.work_units
                        && usage.work_units <= 2 * last.work_units + 8
                );
                assert!(
                    last.allocation_bytes < usage.allocation_bytes
                        && usage.allocation_bytes <= 2 * last.allocation_bytes + 128
                );
            }
            previous = Some(usage);
        }
    }

    #[test]
    fn repeated_invalid_lists_are_never_published_in_the_render_cache() {
        let mut vm = Vm::default();
        let dotted = vm
            .heap
            .alloc(Object::Pair(Value::Nil, Value::Boolean(false), true))
            .unwrap();
        let mut captures = RenderCaptures::new(&[]);
        for _ in 0..2 {
            let error = captures.elements(&vm, &dotted).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Type);
            assert!(captures.lists.is_empty());
        }
        let list = vm.list(&[Value::Boolean(true)], Value::Nil, true).unwrap();
        assert_eq!(
            captures.elements(&vm, &list).unwrap(),
            &[Value::Boolean(true)]
        );
        assert_eq!(captures.lists.len(), 1);
    }

    #[test]
    fn failed_template_workspace_allows_the_next_evaluation() {
        let mut vm = Vm::default();
        let error = repeated(&mut vm, vec![Value::Nil; 4096]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        vm.attach_budget(None);
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }

    #[test]
    fn repeated_captures_use_their_own_dimensions_and_require_equal_lengths() {
        let mut vm = Vm::default();
        let program = "(import (rnrs))
          (define-syntax rows
            (lambda (s)
              (syntax-case s ()
                ((_ ((x ...) ...) ((y ...) ...))
                 #'(list (list (list x y x) ...) ...)))))
          (rows ((1 2) () (3)) ((10 20) () (30)))";
        assert_eq!(
            vm.eval(program).unwrap().values,
            ["(((1 10 1) (2 20 2)) () ((3 30 3)))"]
        );
        let invalid = program.replace("((10 20) () (30))", "((10) () (30))");
        let error = vm.eval(&invalid).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Syntax);
        assert!(error.message.contains("repetition lengths differ"));
    }
}

#[cfg(test)]
mod capture_workspace_tests {
    use super::*;
    use crate::{ResourceLimits, resources::ResourceBudget};

    fn machine(allocation: u64) -> Vm {
        let mut vm = Vm::default();
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: allocation,
                snapshot_bytes: 0,
                source_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
        vm
    }

    #[test]
    fn capture_array_rejection_precedes_pair_allocation() {
        let mut vm = machine(32);
        let many = Capture::Many((0..16).map(|_| Capture::One(Value::Nil)).collect());
        let live = vm.heap.live;
        let error = capture(&mut vm, &many, 0).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(vm.heap.live, live);
        assert_eq!(vm.resources().allocation_bytes, 0);
    }

    #[test]
    fn capture_array_for_pattern_result_is_charged_before_building_the_list() {
        let mut vm = Vm::default();
        let plan = vm
            .heap
            .alloc(Object::SyntaxPlan(triomphe::Arc::new(Plan::Pattern {
                pattern: Pattern::Variable("x".into()),
                variables: vec!["x".into()],
            })))
            .unwrap();
        let slot = core::mem::size_of::<(&str, Capture)>() as u64 + 32;
        for (extra, success) in [(0, false), (core::mem::size_of::<Value>() as u64, true)] {
            vm.attach_budget(Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: slot + 32 + extra,
                    snapshot_bytes: 0,
                    source_bytes: 0,
                    ..Default::default()
                })
                .unwrap(),
            ));
            let result = call(
                &mut vm,
                "%syntax-match",
                vec![plan.clone(), Value::Character('x')],
            );
            if success {
                let Ok(Action::Return(values)) = result else {
                    panic!("expected captures")
                };
                assert!(matches!(
                    vm.heap.get(&values[0]),
                    Ok(Object::Pair(Value::Character('x'), Value::Nil, true))
                ));
                assert_eq!(vm.resources().allocation_bytes, slot + 32 + extra);
            } else {
                assert!(matches!(result, Err(ref e) if e.kind == ErrorKind::Resource));
            }
        }
    }

    #[test]
    fn a_capture_checks_space_before_changing_the_table() {
        let mut vm = machine(1);
        let pattern = Pattern::Variable("x".into());
        let mut captures = Captures::new();
        let result = matches(&mut vm, &pattern, &Value::Nil, &mut captures, 0);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(captures.is_empty());
    }

    #[test]
    fn ellipsis_bounds_the_temporary_cursor_array_without_variables() {
        let mut vm = machine(100);
        let patterns = [(Pattern::Any, true)];
        let items = vec![Value::Nil; 256];
        let values = Cursor::Items(&items, 0);
        let mut captures = Captures::new();
        let result = sequence(&mut vm, &patterns, None, values, &mut captures, 0);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(captures.is_empty());
    }

    #[test]
    fn matching_checks_vector_copy_and_list_cycle_storage() {
        for vector in [true, false] {
            let mut vm = Vm::default();
            let items = vec![Value::Nil; 128];
            let (input, pattern) = if vector {
                (
                    vm.heap.alloc(Object::Vector(items, true)).unwrap(),
                    Pattern::Vector(Vec::new()),
                )
            } else {
                (
                    vm.list(&items, Value::Nil, true).unwrap(),
                    Pattern::List(Vec::new(), None),
                )
            };
            let budget = ResourceBudget::new(ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap();
            vm.attach_budget(Some(budget));
            let error = matches(&mut vm, &pattern, &input, &mut Captures::new(), 0).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
        }
    }

    #[test]
    fn shorter_repetition_preserves_prefix_suffix_and_nested_groups() {
        let mut vm = Vm::default();
        let program = "(import (rnrs)) (define-syntax split (lambda (stx)
            (syntax-case stx () ((_ prefix (x ...) ... tail)
             #'(list prefix (list (list x ...) ...) tail)))))
            (split 1 (2 3) () (4) 5)";
        assert_eq!(vm.eval(program).unwrap().values, ["(1 ((2 3) () (4)) 5)"]);
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    #[test]
    fn pattern_matching_and_template_rendering_poll_evaluation_cancellation() {
        let mut vm = Vm::default();
        let pattern = Pattern::Variable("x".into());
        let template = Template::Constant(Box::new(Wrapped {
            datum: Datum::Symbol("x".into(), None).into(),
            context: triomphe::Arc::new(Context::default()),
        }));
        let token = vm.cancellation.clone();
        token.cancel();
        assert_eq!(
            matches(
                &mut vm,
                &pattern,
                &Value::Symbol("x".into()),
                &mut Captures::new(),
                0
            )
            .unwrap_err()
            .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(
            render(&mut vm, &template, &mut RenderCaptures::new(&[]), 0)
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Pattern {
    Any,
    Variable(String),
    Literal(Box<Wrapped>),
    Constant(crate::Datum),
    List(Vec<(Pattern, bool)>, Option<Box<Pattern>>),
    Vector(Vec<(Pattern, bool)>),
}
#[derive(Clone, Debug)]
pub(crate) enum Template {
    Constant(Box<Wrapped>),
    Variable {
        index: usize,
        axes: core::ops::Range<usize>,
    },
    List(
        Vec<(Template, usize)>,
        Option<Box<Template>>,
        Option<crate::SourceSpan>,
    ),
    Vector(Vec<(Template, usize)>, Option<crate::SourceSpan>),
}
#[derive(Clone, Debug)]
pub(crate) enum Plan {
    Pattern {
        pattern: Pattern,
        variables: Vec<String>,
    },
    Template(Template),
    Derived(triomphe::Arc<crate::compiler::syntax_rules::Transformer>),
}
fn copy_elements<T, U>(items: &[T], mut copy: impl FnMut(&T) -> Result<U>) -> Result<Vec<U>> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(items.len())
        .map_err(|_| Error::allocation_failed("Cannot copy syntax plan elements"))?;
    for item in items {
        result.push(copy(item)?);
    }
    Ok(result)
}

impl Template {
    fn try_copy(&self, cancel: &crate::Cancellation) -> Result<Self> {
        cancel.check()?;
        let copy_part = |(part, axes): &(Self, usize)| Ok((part.try_copy(cancel)?, *axes));
        Ok(match self {
            Self::Constant(wrapped) => Self::Constant(syntax_box((**wrapped).clone())?),
            Self::Variable { index, axes } => Self::Variable {
                index: *index,
                axes: axes.clone(),
            },
            Self::List(parts, tail, span) => Self::List(
                copy_elements(parts, copy_part)?,
                tail.as_deref()
                    .map(|node| syntax_box(node.try_copy(cancel)?))
                    .transpose()?,
                span.clone(),
            ),
            Self::Vector(parts, span) => {
                Self::Vector(copy_elements(parts, copy_part)?, span.clone())
            }
        })
    }

    pub fn dynamic(&self) -> bool {
        !matches!(self, Self::Constant(_))
    }
    pub fn drives(&self, depth: usize, token: &crate::Cancellation) -> Result<bool> {
        token.check()?;
        Ok(match self {
            Self::Variable { axes, .. } => axes.contains(&depth),
            Self::List(items, _, _) | Self::Vector(items, _) => {
                for (item, _) in items {
                    if item.drives(depth, token)? {
                        return Ok(true);
                    }
                }
                if let Self::List(_, Some(tail), _) = self {
                    return tail.drives(depth, token);
                }
                false
            }
            _ => false,
        })
    }
    pub fn into_constant_datum(self) -> Datum {
        if let Self::Constant(s) = self {
            // 仅在构建常量列表或向量时消费刚生成的子模板。
            triomphe::Arc::try_unwrap(s.datum).expect("fresh constant template")
        } else {
            unreachable!("static template invariant")
        }
    }
    fn visit(&mut self, f: &mut impl FnMut(&mut Wrapped)) {
        match self {
            Self::Constant(s) => f(s),
            Self::List(items, tail, _) => {
                for (t, _) in items {
                    t.visit(f);
                }
                if let Some(t) = tail {
                    t.visit(f);
                }
            }
            Self::Vector(items, _) => {
                for (t, _) in items {
                    t.visit(f);
                }
            }
            _ => {}
        }
    }
    fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        scan.visit()?;
        match self {
            Self::Constant(s) => s.datum.trace_roots(out, scan)?,
            Self::List(items, tail, _) => {
                for (t, _) in items {
                    t.roots(out, scan)?;
                }
                if let Some(t) = tail {
                    t.roots(out, scan)?;
                }
            }
            Self::Vector(items, _) => {
                for (t, _) in items {
                    t.roots(out, scan)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl Pattern {
    fn try_copy(&self, cancel: &crate::Cancellation) -> Result<Self> {
        cancel.check()?;
        let copy_part = |(part, repeated): &(Self, bool)| Ok((part.try_copy(cancel)?, *repeated));
        Ok(match self {
            Self::Any => Self::Any,
            Self::Variable(name) => Self::Variable(identifier_text(name)?),
            Self::Literal(wrapped) => Self::Literal(syntax_box((**wrapped).clone())?),
            Self::Constant(datum) => Self::Constant(datum.copy_for_location(Some(cancel))?),
            Self::List(parts, tail) => Self::List(
                copy_elements(parts, copy_part)?,
                tail.as_deref()
                    .map(|node| syntax_box(node.try_copy(cancel)?))
                    .transpose()?,
            ),
            Self::Vector(parts) => Self::Vector(copy_elements(parts, copy_part)?),
        })
    }

    fn visit(&mut self, f: &mut impl FnMut(&mut Wrapped)) {
        match self {
            Self::Literal(s) => f(s),
            Self::List(items, tail) => {
                for (p, _) in items {
                    p.visit(f);
                }
                if let Some(p) = tail {
                    p.visit(f);
                }
            }
            Self::Vector(items) => {
                for (p, _) in items {
                    p.visit(f);
                }
            }
            _ => {}
        }
    }
    fn variables<'a>(&'a self, vm: &Vm, out: &mut Vec<&'a str>) -> Result<()> {
        vm.charge_work(1)?;
        match self {
            Self::Variable(name) => scratch_push(vm, out, name.as_str())?,
            Self::List(items, tail) => {
                for (p, _) in items {
                    p.variables(vm, out)?;
                }
                if let Some(p) = tail {
                    p.variables(vm, out)?;
                }
            }
            Self::Vector(items) => {
                for (p, _) in items {
                    p.variables(vm, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        scan.visit()?;
        match self {
            Self::Literal(s) => s.datum.trace_roots(out, scan)?,
            Self::List(items, tail) => {
                for (p, _) in items {
                    p.roots(out, scan)?;
                }
                if let Some(p) = tail {
                    p.roots(out, scan)?;
                }
            }
            Self::Vector(items) => {
                for (p, _) in items {
                    p.roots(out, scan)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl Plan {
    pub(crate) fn try_copy(&self, cancel: &crate::Cancellation) -> Result<Self> {
        cancel.check()?;
        Ok(match self {
            Self::Pattern { pattern, variables } => Self::Pattern {
                pattern: pattern.try_copy(cancel)?,
                variables: copy_elements(variables, |name| {
                    cancel.check()?;
                    identifier_text(name)
                })?,
            },
            Self::Template(template) => Self::Template(template.try_copy(cancel)?),
            Self::Derived(transformer) => Self::Derived(transformer.clone()),
        })
    }

    pub fn stamp(
        &mut self,
        epoch: usize,
        budget: Option<&crate::resources::ResourceBudget>,
    ) -> Result<()> {
        let mut failure = None;
        let mut stamp = |s: &mut Wrapped| {
            if s.context.epoch == 0 && failure.is_none() {
                if triomphe::Arc::strong_count(&s.context) > 1 {
                    if let Some(budget) = budget {
                        if let Err(error) = budget.allocate(s.context.bytes() as u64) {
                            failure = Some(error);
                            return;
                        }
                    }
                }
                triomphe::Arc::make_mut(&mut s.context).epoch = epoch + 1;
            }
        };
        match self {
            Self::Pattern { pattern, .. } => pattern.visit(&mut stamp),
            Self::Template(t) => t.visit(&mut stamp),
            Self::Derived(_) => {}
        }
        failure.map_or(Ok(()), Err)
    }
    pub fn bytes(&self) -> usize {
        fn pattern(p: &Pattern) -> usize {
            core::mem::size_of::<Pattern>()
                + match p {
                    Pattern::Any => 0,
                    Pattern::Variable(s) => s.len(),
                    Pattern::Literal(s) => s.bytes(),
                    Pattern::Constant(d) => d.payload_bytes(),
                    Pattern::List(items, tail) => {
                        items.iter().map(|(p, _)| pattern(p)).sum::<usize>()
                            + tail.as_deref().map_or(0, pattern)
                    }
                    Pattern::Vector(items) => items.iter().map(|(p, _)| pattern(p)).sum(),
                }
        }
        fn template(t: &Template) -> usize {
            core::mem::size_of::<Template>()
                + match t {
                    Template::Constant(s) => s.bytes(),
                    Template::Variable { .. } => 0,
                    Template::List(items, tail, _) => {
                        items.iter().map(|(t, _)| template(t)).sum::<usize>()
                            + tail.as_deref().map_or(0, template)
                    }
                    Template::Vector(items, _) => items.iter().map(|(t, _)| template(t)).sum(),
                }
        }
        core::mem::size_of::<Self>()
            + match self {
                Self::Pattern {
                    pattern: p,
                    variables,
                } => {
                    pattern(p)
                        + variables
                            .iter()
                            .map(|s| s.len() + core::mem::size_of::<String>())
                            .sum::<usize>()
                }
                Self::Template(t) => template(t),
                Self::Derived(t) => format!("{t:?}").len(),
            }
    }
    pub fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        scan.visit()?;
        match self {
            Self::Pattern { pattern, .. } => pattern.roots(out, scan),
            Self::Template(t) => t.roots(out, scan),
            Self::Derived(t) => t.roots(out, scan),
        }
    }
}
enum Capture {
    One(Value),
    Many(Vec<Capture>),
}
// 编译器保证每个模式变量只出现一次。成功匹配按模式遍历顺序追加捕获。
type Captures<'a> = Vec<(&'a str, Capture)>;

fn reserve_capture_slots<T>(slots: &mut Vec<T>, count: usize) -> Result<()> {
    slots
        .try_reserve(count)
        .map_err(|_| Error::allocation_failed("Syntax capture storage exhausted"))
}

fn scratch_push<T>(vm: &Vm, items: &mut Vec<T>, value: T) -> Result<()> {
    reserve_next_slot(vm, items)?;
    items.push(value);
    Ok(())
}

pub(super) fn reserve_next_slot<T>(vm: &Vm, items: &mut Vec<T>) -> Result<()> {
    if items.len() == items.capacity() {
        let extra = items.len().max(1);
        let bytes = extra.saturating_mul(core::mem::size_of::<T>());
        crate::runtime_costs::reserve(vm, extra as u64, bytes as u64)?;
        items
            .try_reserve_exact(extra)
            .map_err(|_| Error::allocation_failed("Syntax pattern workspace exhausted"))?;
    }
    Ok(())
}

pub(super) fn workspace<T>(vm: &Vm, count: usize) -> Result<Vec<T>> {
    let bytes = count.saturating_mul(core::mem::size_of::<T>());
    crate::runtime_costs::reserve(vm, count as u64, bytes as u64)?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| Error::allocation_failed("Syntax vector workspace exhausted"))?;
    Ok(values)
}

fn reserve_capture_entry(vm: &Vm, name: &str) -> Result<()> {
    // Pattern keys borrow the compiled pattern. Charge the table slot and lookup work.
    let bytes = core::mem::size_of::<(&str, Capture)>() + 32;
    crate::runtime_costs::reserve(vm, 1 + (name.len() as u64).div_ceil(32), bytes as u64)
}
#[derive(Clone)]
enum Cursor<'a> {
    Value(Value),
    Wrapped(triomphe::Arc<Wrapped>, usize),
    Items(&'a [Value], usize),
}

fn visit_pair(vm: &Vm, seen: &mut ActiveObjects, cursor: &Cursor<'_>) -> Result<()> {
    if let Cursor::Value(Value::Object(id)) = cursor {
        seen.enter(vm, *id, "Cyclic syntax-case input")?;
    }
    Ok(())
}

impl Cursor<'_> {
    // 点对可以匹配带尾部的模式。先检查整个 cdr 链是否有环，匹配时再构造 car。
    fn check_list_input(&self, vm: &mut Vm, depth: usize) -> Result<bool> {
        let mut cursor = self.clone();
        let mut seen = ActiveObjects::default();
        let mut found_pair = false;
        loop {
            visit_pair(vm, &mut seen, &cursor)?;
            let Some(rest) = cursor.advance(vm, depth, None)? else {
                return if found_pair {
                    Ok(true)
                } else {
                    cursor.empty(vm, depth)
                };
            };
            found_pair = true;
            cursor = rest;
        }
    }
    fn materialize(&self, vm: &mut Vm) -> Result<Value> {
        match self {
            Self::Value(v) => Ok(v.clone()),
            Self::Wrapped(parent, index) => {
                let Datum::List(items, tail, _) = parent.datum.as_ref() else {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Invalid wrapped list cursor",
                    ));
                };
                if *index < items.len() {
                    vm.reserve_syntax_children(&items[*index..], tail.as_deref())?;
                    vm.heap.alloc(Object::Syntax(crate::syntax::share(Wrapped {
                        datum: crate::syntax::share(Datum::copy_list_tail(
                            &items[*index..],
                            tail.as_deref(),
                            &vm.cancellation,
                        )?)?,
                        context: parent.context.clone(),
                    })?))
                } else if let Some(tail) = tail {
                    child(vm, tail, parent)
                } else {
                    vm.heap.alloc(Object::Syntax(crate::syntax::share(Wrapped {
                        datum: crate::syntax::share(Datum::List(Vec::new(), None, None))?,
                        context: parent.context.clone(),
                    })?))
                }
            }
            Self::Items(items, index) => vm.list(&items[*index..], Value::Nil, true),
        }
    }
    fn uncons(&self, vm: &mut Vm, depth: usize) -> Result<Option<(Value, Self)>> {
        let mut head = Value::Unspecified;
        Ok(self
            .advance(vm, depth, Some(&mut head))?
            .map(|rest| (head, rest)))
    }
    fn advance(&self, vm: &mut Vm, depth: usize, head: Option<&mut Value>) -> Result<Option<Self>> {
        tick(vm, depth)?;
        match self {
            Self::Value(v) => match vm.heap.get_optional(v) {
                Some(object) if object.is_pair() => {
                    let (car, cdr, _) = vm.heap.pair_fields(v).expect("pair fields");
                    if let Some(head) = head {
                        *head = car.clone();
                    }
                    Ok(Some(Self::Value(cdr)))
                }
                Some(Object::Syntax(s)) => match s.datum.as_ref() {
                    Datum::List(..) => Self::Wrapped(s.clone(), 0).advance(vm, depth + 1, head),
                    Datum::Embedded(v) => Self::Value(v.clone()).advance(vm, depth + 1, head),
                    _ => Ok(None),
                },
                _ => Ok(None),
            },
            Self::Wrapped(parent, index) => {
                let Datum::List(items, tail, _) = parent.datum.as_ref() else {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Invalid list syntax cursor",
                    ));
                };
                if let Some(d) = items.get(*index) {
                    if let Some(head) = head {
                        *head = child(vm, d, parent)?;
                    }
                    Ok(Some(Self::Wrapped(parent.clone(), index + 1)))
                } else if let Some(tail) = tail {
                    Self::Value(child(vm, tail, parent)?).advance(vm, depth + 1, head)
                } else {
                    Ok(None)
                }
            }
            Self::Items(items, index) => Ok(items.get(*index).map(|v| {
                if let Some(head) = head {
                    *head = v.clone();
                }
                Self::Items(items, index + 1)
            })),
        }
    }
    fn empty(&self, vm: &mut Vm, depth: usize) -> Result<bool> {
        tick(vm, depth)?;
        match self {
            Self::Items(items, index) => Ok(*index == items.len()),
            Self::Wrapped(parent, index) => {
                let Datum::List(items, tail, _) = parent.datum.as_ref() else {
                    return Ok(false);
                };
                if *index != items.len() {
                    return Ok(false);
                }
                match tail {
                    Some(d) => Self::Value(child(vm, d, parent)?).empty(vm, depth + 1),
                    None => Ok(true),
                }
            }
            Self::Value(v) if *v == Value::Nil => Ok(true),
            Self::Value(v) => match vm.heap.get_optional(v) {
                Some(Object::Syntax(s)) => match s.datum.as_ref() {
                    Datum::List(..) => Self::Wrapped(s.clone(), 0).empty(vm, depth + 1),
                    Datum::Embedded(v) => Self::Value(v.clone()).empty(vm, depth + 1),
                    _ => Ok(false),
                },
                _ => Ok(false),
            },
        }
    }
}
fn matches<'a>(
    vm: &mut Vm,
    p: &'a Pattern,
    v: &Value,
    captures: &mut Captures<'a>,
    depth: usize,
) -> Result<bool> {
    tick(vm, depth)?;
    match p {
        Pattern::Any => Ok(true),
        Pattern::Variable(name) => {
            reserve_capture_entry(vm, name)?;
            reserve_capture_slots(captures, 1)?;
            captures.push((name.as_str(), Capture::One(v.clone())));
            Ok(true)
        }
        Pattern::Literal(literal) => match identifier(vm, v) {
            Ok(s) => free_identifiers_equal(vm, literal, &s),
            Err(_) => Ok(false),
        },
        Pattern::Constant(expected) => {
            let value = strip(vm, v, 0, &mut ActiveObjects::default())?;
            match vm.export(&value) {
                Ok(actual) => Ok(actual == *expected),
                Err(e) if matches!(e.kind, ErrorKind::Resource | ErrorKind::Cancelled) => Err(e),
                Err(_) => Ok(false),
            }
        }
        Pattern::List(pattern, tail) => {
            let cursor = Cursor::Value(v.clone());
            if !cursor.check_list_input(vm, depth + 1)? {
                return Ok(false);
            }
            sequence(vm, pattern, tail.as_deref(), cursor, captures, depth + 1)
        }
        Pattern::Vector(pattern) => {
            let items = match vm.heap.get_optional(v) {
                Some(Object::Vector(items, _)) => {
                    let mut copy = workspace(vm, items.len())?;
                    copy.extend_from_slice(items);
                    copy
                }
                Some(Object::Syntax(s)) => {
                    let Datum::Vector(items, _) = s.datum.as_ref() else {
                        return Ok(false);
                    };
                    let mut values = workspace(vm, items.len())?;
                    let s = s.clone();
                    let Datum::Vector(items, _) = s.datum.as_ref() else {
                        unreachable!()
                    };
                    for d in items {
                        values.push(child(vm, d, &s)?);
                    }
                    values
                }
                _ => return Ok(false),
            };
            sequence(
                vm,
                pattern,
                None,
                Cursor::Items(&items, 0),
                captures,
                depth + 1,
            )
        }
    }
}
fn sequence<'a>(
    vm: &mut Vm,
    mut patterns: &'a [(Pattern, bool)],
    tail: Option<&'a Pattern>,
    mut cursor: Cursor<'_>,
    captures: &mut Captures<'a>,
    depth: usize,
) -> Result<bool> {
    tick(vm, depth)?;
    while let Some((p, repeat)) = patterns.first() {
        if !repeat {
            let Some((head, rest)) = cursor.uncons(vm, depth + 1)? else {
                return Ok(false);
            };
            if !matches(vm, p, &head, captures, depth + 1)? {
                return Ok(false);
            }
            cursor = rest;
            patterns = &patterns[1..];
            continue;
        }
        let mut values = Vec::new();
        let initial = cursor.clone();
        let mut seen = ActiveObjects::default();
        loop {
            visit_pair(vm, &mut seen, &cursor)?;
            let Some((head, rest)) = cursor.uncons(vm, depth + 1)? else {
                break;
            };
            scratch_push(vm, &mut values, (head, rest.clone()))?;
            cursor = rest;
        }
        let mut names = Vec::new();
        p.variables(vm, &mut names)?;
        let Some(count) = values.len().checked_sub(patterns.len() - 1) else {
            return Ok(false);
        };
        for &name in &names {
            reserve_capture_entry(vm, name)?;
        }
        let mut many = Vec::new();
        reserve_capture_slots(&mut many, names.len())?;
        many.extend(names.into_iter().map(|name| (name, Vec::new())));
        for (value, _) in &values[..count] {
            let mut one = Captures::new();
            if !matches(vm, p, value, &mut one, depth + 1)? {
                return Ok(false);
            }
            if one.len() != many.len() {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Missing syntax capture",
                ));
            }
            for ((name, items), (key, captured)) in many.iter_mut().zip(one) {
                // 名字均借自同一棵不可变模式，嵌套重复也保持该顺序。
                if !core::ptr::eq(*name, key) {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Unexpected syntax capture",
                    ));
                }
                scratch_push(vm, items, captured)?;
            }
        }
        // Each variable is bound once per pattern. The suffix can match independently.
        let mut suffix = Captures::new();
        let rest = values[..count].last().map_or(&initial, |(_, rest)| rest);
        if sequence(
            vm,
            &patterns[1..],
            tail,
            rest.clone(),
            &mut suffix,
            depth + 1,
        )? {
            for name in many
                .iter()
                .map(|item| item.0)
                .chain(suffix.iter().map(|item| item.0))
            {
                reserve_capture_entry(vm, name)?;
            }
            reserve_capture_slots(captures, many.len().saturating_add(suffix.len()))?;
            captures.extend(
                many.into_iter()
                    .map(|(name, items)| (name, Capture::Many(items))),
            );
            captures.extend(suffix);
            return Ok(true);
        }
        return Ok(false);
    }
    if let Some(p) = tail {
        let value = cursor.materialize(vm)?;
        matches(vm, p, &value, captures, depth + 1)
    } else {
        cursor.empty(vm, depth + 1)
    }
}
fn capture(vm: &mut Vm, c: &Capture, depth: usize) -> Result<Value> {
    tick(vm, depth)?;
    match c {
        Capture::One(v) => Ok(v.clone()),
        Capture::Many(items) => {
            let mut values = workspace(vm, items.len())?;
            for item in items {
                values.push(capture(vm, item, depth + 1)?);
            }
            vm.list(&values, Value::Nil, true)
        }
    }
}
struct RenderCaptures<'a> {
    args: &'a [Value],
    path: Vec<usize>,
    lists: hashbrown::HashTable<(usize, Vec<Value>)>,
}

impl<'a> RenderCaptures<'a> {
    fn new(args: &'a [Value]) -> Self {
        Self {
            args,
            path: Vec::new(),
            lists: hashbrown::HashTable::new(),
        }
    }

    fn elements(&mut self, vm: &Vm, value: &Value) -> Result<&[Value]> {
        if *value == Value::Nil {
            return Ok(&[]);
        }
        vm.charge_work(1)?;
        let id = crate::vm::object_id(value)?;
        let hash = hash_object_id(&id);
        // 渲染期间无法调用 Scheme 回调，已读列表在本次调用中保持有效。
        let vacant = match self.lists.find_entry(hash, |entry| entry.0 == id) {
            Ok(entry) => return Ok(&entry.into_mut().1),
            Err(vacant) => vacant,
        };
        let checked = vm.elements(value)?;
        crate::runtime_costs::reserve(
            vm,
            1,
            (core::mem::size_of::<(usize, Vec<Value>)>() + 32) as u64,
        )?;
        let table = vacant.into_table();
        let rehash = |entry: &(usize, Vec<Value>)| hash_object_id(&entry.0);
        table
            .try_reserve(1, rehash)
            .map_err(|_| Error::allocation_failed("Syntax render cache exhausted"))?;
        Ok(&table
            .insert_unique(hash, (id, checked), rehash)
            .into_mut()
            .1)
    }

    fn navigate(&mut self, vm: &Vm, index: usize, first_axis: usize) -> Result<Value> {
        let mut value = self
            .args
            .get(index)
            .cloned()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing template capture"))?;
        for level in first_axis..self.path.len() {
            let offset = self.path[level];
            value = self
                .elements(vm, &value)?
                .get(offset)
                .cloned()
                .ok_or_else(|| {
                    Error::try_message(ErrorKind::Syntax, "Template repetition index out of bounds")
                })?;
        }
        Ok(value)
    }
}
fn repeat_count(
    vm: &Vm,
    t: &Template,
    captures: &mut RenderCaptures<'_>,
    count: &mut Option<usize>,
) -> Result<()> {
    vm.charge_work(1)?;
    match t {
        Template::Variable { index, axes } if axes.contains(&captures.path.len()) => {
            let value = captures.navigate(vm, *index, axes.start)?;
            let size = captures.elements(vm, &value)?.len();
            if count.is_some_and(|n| n != size) {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Template repetition lengths differ",
                ));
            }
            *count = Some(size);
        }
        Template::List(items, tail, _) => {
            for (t, _) in items {
                repeat_count(vm, t, captures, count)?;
            }
            if let Some(t) = tail {
                repeat_count(vm, t, captures, count)?;
            }
        }
        Template::Vector(items, _) => {
            for (t, _) in items {
                repeat_count(vm, t, captures, count)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn repeat(
    vm: &mut Vm,
    t: &Template,
    n: usize,
    captures: &mut RenderCaptures<'_>,
    out: &mut Vec<Value>,
    depth: usize,
) -> Result<()> {
    tick(vm, depth)?;
    if n == 0 {
        reserve_next_slot(vm, out)?;
        out.push(render(vm, t, captures, depth + 1)?);
        return Ok(());
    }
    let mut count = None;
    repeat_count(vm, t, captures, &mut count)?;
    let count = count.ok_or_else(|| {
        Error::try_message(
            ErrorKind::Syntax,
            "No repeated capture drives template ellipsis",
        )
    })?;
    for index in 0..count {
        scratch_push(vm, &mut captures.path, index)?;
        let step = repeat(vm, t, n - 1, captures, out, depth + 1);
        captures.path.pop();
        step?;
        if out.len() > vm.limits.syntax_nodes {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Syntax template size exceeded",
            ));
        }
    }
    Ok(())
}
fn render(
    vm: &mut Vm,
    t: &Template,
    captures: &mut RenderCaptures<'_>,
    depth: usize,
) -> Result<Value> {
    tick(vm, depth)?;
    match t {
        Template::Variable { index, axes } => captures.navigate(vm, *index, axes.start),
        Template::Constant(s) => vm.heap.alloc(Object::Syntax(share((**s).clone())?)),
        Template::List(items, tail, source) => {
            let mut out = Vec::new();
            for (t, n) in items {
                repeat(vm, t, *n, captures, &mut out, depth + 1)?;
            }
            let tail = tail
                .as_deref()
                .map(|t| render(vm, t, captures, depth + 1))
                .transpose()?
                .unwrap_or(Value::Nil);
            let value = vm.list(&out, tail, true)?;
            vm.heap.set_source(&value, source.as_ref())?;
            Ok(value)
        }
        Template::Vector(items, source) => {
            let mut out = Vec::new();
            for (t, n) in items {
                repeat(vm, t, *n, captures, &mut out, depth + 1)?;
            }
            let value = vm.heap.alloc(Object::Vector(out, true))?;
            vm.heap.set_source(&value, source.as_ref())?;
            Ok(value)
        }
    }
}
pub(super) fn call(vm: &mut Vm, name: &str, a: Vec<Value>) -> Result<Action> {
    if a.is_empty() || name == "%syntax-match" && a.len() != 2 {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Syntax plan arguments mismatch",
        ));
    }
    let plan = match vm.heap.get(&a[0])? {
        Object::SyntaxPlan(plan) => plan.clone(),
        _ => return Err(assertion("Expected syntax plan")),
    };
    let value = match (name, plan.as_ref()) {
        ("%syntax-match", Plan::Pattern { pattern, variables }) => {
            let mut captures = Captures::new();
            if !matches(vm, pattern, &a[1], &mut captures, 0)? {
                Value::Boolean(false)
            } else {
                let mut out = workspace(vm, variables.len())?;
                // 编译出的绑定表按名称排序，捕获来自模式遍历，两个顺序可能不同。
                captures.sort_unstable_by(|left, right| left.0.cmp(right.0));
                for name in variables {
                    let index = captures
                        .binary_search_by(|entry| entry.0.cmp(name))
                        .map_err(|_| {
                            Error::try_message(ErrorKind::State, "Missing pattern capture")
                        })?;
                    out.push(capture(vm, &captures[index].1, 0)?);
                }
                vm.list(&out, Value::Nil, true)?
            }
        }
        ("%syntax-render", Plan::Template(t)) => {
            render(vm, t, &mut RenderCaptures::new(&a[1..]), 0)?
        }
        _ => return Err(assertion("Invalid syntax plan operation")),
    };
    Action::return_values([value])
}
