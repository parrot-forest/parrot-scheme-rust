use super::*;
use crate::Cancellation;
use crate::resources::ResourceBudget;

enum CopyWork<'a> {
    Datum(&'a Datum),
    Data(core::slice::Iter<'a, Datum>),
    Pattern(&'a Pattern),
    Patterns(core::slice::Iter<'a, (Pattern, bool)>),
    Rule(&'a Rule),
    Rules(core::slice::Iter<'a, Rule>),
    Transformer(&'a Transformer),
    Plan(&'a crate::syntax::Plan),
    SyntaxPattern(&'a crate::syntax::Pattern),
    SyntaxPatterns(core::slice::Iter<'a, (crate::syntax::Pattern, bool)>),
    Template(&'a crate::syntax::Template),
    Templates(core::slice::Iter<'a, (crate::syntax::Template, usize)>),
}

pub(in crate::compiler) trait CopySource {
    fn cancellation(&self) -> &Cancellation;
    fn budget(&self) -> Option<&ResourceBudget>;
}

impl CopySource for Compiler<'_> {
    fn cancellation(&self) -> &Cancellation {
        &self.expansion.cancellation
    }
    fn budget(&self) -> Option<&ResourceBudget> {
        self.expansion.budget.as_ref()
    }
}

impl CopySource for crate::Vm {
    fn cancellation(&self) -> &Cancellation {
        &self.cancellation
    }
    fn budget(&self) -> Option<&ResourceBudget> {
        self.heap.budget.as_ref()
    }
}

pub(in crate::compiler) fn charge(c: &impl CopySource, bytes: u64, work: u64) -> Result<()> {
    c.cancellation().check()?;
    if let Some(budget) = c.budget() {
        budget.reserve(bytes, 0, 0, work)?;
    }
    Ok(())
}

pub(in crate::compiler) fn text(c: &impl CopySource, value: &str) -> Result<()> {
    charge(
        c,
        (value.len() as u64).saturating_add(32),
        value.len() as u64,
    )
}

pub(super) fn binding(c: &impl CopySource, value: &IdentifierBinding) -> Result<()> {
    match value {
        IdentifierBinding::Runtime(name)
        | IdentifierBinding::Standard(name)
        | IdentifierBinding::Syntax(name)
        | IdentifierBinding::Unbound(name) => text(c, name),
        IdentifierBinding::Macro(_) => charge(c, 0, 1),
    }
}

pub(in crate::compiler) fn definition(
    c: &impl CopySource,
    reference: &DefinitionReference,
) -> Result<()> {
    text(c, &reference.key)?;
    charge(
        c,
        (reference.regions.len() as u64).saturating_mul(core::mem::size_of::<usize>() as u64),
        reference.regions.len() as u64,
    )
}

fn push<'a>(
    budget: &ResourceBudget,
    cancellation: &Cancellation,
    pending: &mut Vec<CopyWork<'a>>,
    item: CopyWork<'a>,
) -> Result<()> {
    cancellation.check()?;
    if pending.len() == pending.capacity() {
        let extra = pending.len().max(1);
        let bytes = pending
            .len()
            .saturating_add(extra)
            .saturating_mul(core::mem::size_of::<CopyWork<'_>>());
        budget.reserve(bytes as u64, 0, 0, 1)?;
        pending
            .try_reserve_exact(extra)
            .map_err(|_| Error::allocation_failed("Macro copy workspace allocation failed"))?;
    } else {
        budget.work(1)?;
    }
    pending.push(item);
    Ok(())
}

fn reserve(c: &impl CopySource, root: CopyWork<'_>) -> Result<()> {
    c.cancellation().check()?;
    let Some(budget) = c.budget() else {
        return Ok(());
    };
    let mut pending = Vec::new();
    let add = |pending: &mut Vec<_>, item| push(budget, c.cancellation(), pending, item);
    add(&mut pending, root)?;
    // 游标帧让宽容器的预检栈仅随嵌套深度增长；所有拥有数据在实际clone前收费。
    while let Some(item) = pending.pop() {
        // Cursors reuse the traversal stack. Only owned nodes become part of the copy.
        let bytes = match &item {
            CopyWork::Data(_)
            | CopyWork::Patterns(_)
            | CopyWork::SyntaxPatterns(_)
            | CopyWork::Templates(_)
            | CopyWork::Rules(_) => 0,
            CopyWork::Datum(_)
            | CopyWork::Pattern(_)
            | CopyWork::SyntaxPattern(_)
            | CopyWork::Template(_)
            | CopyWork::Rule(_)
            | CopyWork::Plan(_)
            | CopyWork::Transformer(_) => 96,
        };
        charge(c, bytes, 1)?;
        match item {
            CopyWork::Data(mut items) => {
                if let Some(item) = items.next() {
                    add(&mut pending, CopyWork::Data(items))?;
                    add(&mut pending, CopyWork::Datum(item))?;
                }
            }
            CopyWork::Patterns(mut items) => {
                if let Some((item, _)) = items.next() {
                    add(&mut pending, CopyWork::Patterns(items))?;
                    add(&mut pending, CopyWork::Pattern(item))?;
                }
            }
            CopyWork::SyntaxPatterns(mut items) => {
                if let Some((item, _)) = items.next() {
                    add(&mut pending, CopyWork::SyntaxPatterns(items))?;
                    add(&mut pending, CopyWork::SyntaxPattern(item))?;
                }
            }
            CopyWork::Templates(mut items) => {
                if let Some((item, _)) = items.next() {
                    add(&mut pending, CopyWork::Templates(items))?;
                    add(&mut pending, CopyWork::Template(item))?;
                }
            }
            CopyWork::Rules(mut items) => {
                if let Some(item) = items.next() {
                    add(&mut pending, CopyWork::Rules(items))?;
                    add(&mut pending, CopyWork::Rule(item))?;
                }
            }
            CopyWork::Datum(value) => match value {
                Datum::Symbol(name, _) => text(c, name)?,
                Datum::Identifier(id) => {
                    text(c, &id.name)?;
                    text(c, &id.key)?;
                    binding(c, &id.binding)?;
                    if let Some(reference) = &id.definition {
                        definition(c, reference)?;
                    }
                }
                Datum::Literal(value, _) | Datum::Constant(value) => {
                    super::super::reserve_input_nodes(
                        core::iter::once(value),
                        budget,
                        c.cancellation(),
                    )?
                }
                Datum::List(items, tail, _) => {
                    if let Some(tail) = tail {
                        add(&mut pending, CopyWork::Datum(tail))?;
                    }
                    add(&mut pending, CopyWork::Data(items.iter()))?;
                }
                Datum::Vector(items, _) => add(&mut pending, CopyWork::Data(items.iter()))?,
                Datum::RecordSetup(record) => {
                    for name in [&record.name, &record.rtd, &record.rcd] {
                        text(c, name)?;
                    }
                    for scope in &record.initializer_records {
                        charge(c, 64, 1)?;
                        for (name, (rtd, rcd)) in scope.iter() {
                            charge(c, 96, 1)?;
                            for name in [name, rtd, rcd] {
                                text(c, name)?;
                            }
                        }
                    }
                    add(&mut pending, CopyWork::Datum(&record.type_expression))?;
                    add(
                        &mut pending,
                        CopyWork::Datum(&record.constructor_expression),
                    )?;
                }
                Datum::SyntaxPlan(plan) => add(&mut pending, CopyWork::Plan(plan))?,
                Datum::PatternBody(body) => {
                    for (name, _) in &body.variables {
                        text(c, name)?;
                    }
                    add(&mut pending, CopyWork::Datum(&body.expression))?;
                }
                Datum::Unspecified
                | Datum::Boolean(_, _)
                | Datum::Core(_)
                | Datum::Builtin(_)
                | Datum::Embedded(_) => {}
            },
            CopyWork::Pattern(pattern) => match pattern {
                Pattern::Any => {}
                Pattern::Variable(name) => text(c, name)?,
                Pattern::Literal(value) => add(&mut pending, CopyWork::Datum(value))?,
                Pattern::Constant(value) => super::super::reserve_input_nodes(
                    core::iter::once(value),
                    budget,
                    c.cancellation(),
                )?,
                Pattern::List(items, tail) => {
                    if let Some(tail) = tail {
                        add(&mut pending, CopyWork::Pattern(tail))?;
                    }
                    add(&mut pending, CopyWork::Patterns(items.iter()))?;
                }
                Pattern::Vector(items) => add(&mut pending, CopyWork::Patterns(items.iter()))?,
            },
            CopyWork::Rule(rule) => {
                for name in rule.dimensions.keys() {
                    charge(c, 96, 1)?;
                    text(c, name)?;
                }
                add(&mut pending, CopyWork::Pattern(&rule.pattern))?;
                add(&mut pending, CopyWork::Datum(&rule.template))?;
            }
            CopyWork::Transformer(transformer) => {
                for (name, value) in transformer.definitions.iter() {
                    charge(c, 96, 1)?;
                    text(c, name)?;
                    binding(c, value)?;
                }
                for (name, reference) in transformer.definition_references.iter() {
                    charge(c, 96, 1)?;
                    text(c, name)?;
                    definition(c, reference)?;
                }
                for name in &transformer.ellipsis {
                    text(c, name)?;
                }
                if let Some((names, runtime)) = &transformer.enumeration {
                    for name in names {
                        text(c, name)?;
                    }
                    if let Some(runtime) = runtime {
                        text(c, runtime)?;
                    }
                }
                if let Some((slot, _)) = &transformer.procedure {
                    text(c, slot)?;
                }
                for rule in transformer.getter.iter().chain(transformer.setter.iter()) {
                    add(&mut pending, CopyWork::Rule(rule))?;
                }
                add(&mut pending, CopyWork::Rules(transformer.rules.iter()))?;
            }
            CopyWork::Plan(plan) => match plan {
                crate::syntax::Plan::Pattern { pattern, variables } => {
                    for name in variables {
                        text(c, name)?;
                    }
                    add(&mut pending, CopyWork::SyntaxPattern(pattern))?;
                }
                crate::syntax::Plan::Template(template) => {
                    add(&mut pending, CopyWork::Template(template))?
                }
                crate::syntax::Plan::Derived(transformer) => {
                    add(&mut pending, CopyWork::Transformer(transformer))?
                }
            },
            CopyWork::SyntaxPattern(pattern) => match pattern {
                crate::syntax::Pattern::Any => {}
                crate::syntax::Pattern::Variable(name) => text(c, name)?,
                crate::syntax::Pattern::Literal(value) => {
                    add(&mut pending, CopyWork::Datum(&value.datum))?
                }
                crate::syntax::Pattern::Constant(value) => super::super::reserve_input_nodes(
                    core::iter::once(value),
                    budget,
                    c.cancellation(),
                )?,
                crate::syntax::Pattern::List(items, tail) => {
                    if let Some(tail) = tail {
                        add(&mut pending, CopyWork::SyntaxPattern(tail))?;
                    }
                    add(&mut pending, CopyWork::SyntaxPatterns(items.iter()))?;
                }
                crate::syntax::Pattern::Vector(items) => {
                    add(&mut pending, CopyWork::SyntaxPatterns(items.iter()))?
                }
            },
            CopyWork::Template(template) => match template {
                crate::syntax::Template::Constant(value) => {
                    add(&mut pending, CopyWork::Datum(&value.datum))?
                }
                crate::syntax::Template::Variable { .. } => {}
                crate::syntax::Template::List(items, tail, _) => {
                    if let Some(tail) = tail {
                        add(&mut pending, CopyWork::Template(tail))?;
                    }
                    add(&mut pending, CopyWork::Templates(items.iter()))?;
                }
                crate::syntax::Template::Vector(items, _) => {
                    add(&mut pending, CopyWork::Templates(items.iter()))?
                }
            },
        }
    }
    Ok(())
}

pub(in crate::compiler) fn datum(c: &Compiler<'_>, value: &Datum) -> Result<()> {
    reserve(c, CopyWork::Datum(value))
}

impl crate::Vm {
    pub(crate) fn reserve_syntax_plan_copy(&self, plan: &crate::syntax::Plan) -> Result<()> {
        self.charge_work(0)?;
        reserve(self, CopyWork::Plan(plan))
    }

    pub(crate) fn reserve_syntax_children(
        &self,
        items: &[Datum],
        tail: Option<&Datum>,
    ) -> Result<()> {
        self.charge_work(0)?;
        if !items.is_empty() {
            reserve(self, CopyWork::Data(items.iter()))?;
        }
        if let Some(value) = tail {
            reserve(self, CopyWork::Datum(value))?;
        }
        Ok(())
    }
}

pub(in crate::compiler) fn forms(
    c: &Compiler<'_>,
    values: &[Datum],
    tail: Option<&Datum>,
) -> Result<()> {
    reserve(c, CopyWork::Data(values.iter()))?;
    if let Some(tail) = tail {
        datum(c, tail)?;
    }
    Ok(())
}

pub(in crate::compiler) fn entry(c: &Compiler<'_>, name: &str) -> Result<()> {
    charge(c, 96, 1)?;
    text(c, name)
}

pub(in crate::compiler) fn reserve_slots<T>(
    c: &Compiler<'_>,
    values: &mut Vec<T>,
    count: usize,
) -> Result<()> {
    charge(
        c,
        (core::mem::size_of::<T>() as u64).saturating_mul(count as u64),
        count as u64,
    )?;
    values
        .try_reserve(count)
        .map_err(|_| Error::allocation_failed("Macro expansion workspace allocation failed"))
}
