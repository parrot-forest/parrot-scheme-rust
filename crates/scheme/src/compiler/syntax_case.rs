use super::syntax_rules::copy_work;
use super::*;
use crate::name_table::NameTable;
use crate::syntax::{Pattern, Plan, Template, Wrapped};

#[derive(Debug)]
pub(crate) struct Body {
    pub variables: Vec<(String, usize)>,
    pub expression: Datum,
}
#[derive(Default)]
struct TemplateState {
    variables: Vec<(String, usize)>,
    context: Option<triomphe::Arc<crate::syntax::Context>>,
}
fn invalid(message: &str) -> Error {
    Error::try_message(ErrorKind::Syntax, message)
}

fn boxed_node<T>(value: T) -> Result<Box<T>> {
    <Box<T> as fallible_collections::FallibleBox<T>>::try_new(value)
        .map_err(|_| Error::allocation_failed("Syntax node allocation failed"))
}

impl Compiler<'_> {
    fn reserve_wrapper_nodes(&self, count: usize) -> Result<()> {
        copy_work::charge(
            self,
            (count as u64).saturating_mul(core::mem::size_of::<Datum>() as u64),
            count as u64,
        )
    }
    pub(super) fn quasisyntax(&mut self, datum: &Datum) -> Result<Datum> {
        let mut bindings = Vec::new();
        let template = self.quasisyntax_single(datum, 1, 0, &mut bindings)?;
        self.reserve_wrapper_nodes(2)?;
        let syntax = list(vec![core_form("syntax"), template]);
        if bindings.is_empty() {
            return Ok(syntax);
        }
        self.reserve_wrapper_nodes(3)?;
        Ok(list(vec![core_form("with-syntax"), list(bindings), syntax]))
    }

    fn quasisyntax_single(
        &mut self,
        datum: &Datum,
        level: usize,
        depth: usize,
        bindings: &mut Vec<Datum>,
    ) -> Result<Datum> {
        let mut output = Vec::new();
        self.quasisyntax_parts(datum, level, depth, false, bindings, &mut output)?;
        output
            .pop()
            .ok_or_else(|| error("Expected one quasisyntax template"))
    }

    fn quasisyntax_parts(
        &mut self,
        datum: &Datum,
        level: usize,
        depth: usize,
        splicing: bool,
        bindings: &mut Vec<Datum>,
        output: &mut Vec<Datum>,
    ) -> Result<()> {
        self.expansion_tick()?;
        if depth > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Quasisyntax depth exceeded",
            ));
        }
        let (items, tail, vector) = match datum {
            Datum::List(items, tail, _) => (items.as_slice(), tail.as_deref(), false),
            Datum::Vector(items, _) => (items.as_slice(), None, true),
            _ => {
                copy_work::datum(self, datum)?;
                copy_work::reserve_slots(self, output, 1)?;
                output.push(datum.try_copy(&self.expansion.cancellation)?);
                return Ok(());
            }
        };
        let marker = (!vector)
            .then(|| items.first().and_then(|head| self.keyword_ref(head)))
            .flatten();
        let mut next_level = level;
        let mut start = 0;
        match marker {
            Some("unsyntax" | "unsyntax-splicing") => {
                if tail.is_some() {
                    return Err(error("Malformed quasisyntax marker"));
                }
                if level == 1 {
                    let flatten = marker == Some("unsyntax-splicing");
                    if !splicing && (flatten || items.len() != 2) {
                        return Err(error("Misplaced or non-single unsyntax"));
                    }
                    // Each expression is evaluated once outside the repetitions that use it.
                    for expression in &items[1..] {
                        let name = self.fresh_syntax_key()?;
                        self.reserve_wrapper_nodes(if flatten { 4 } else { 2 })?;
                        copy_work::datum(self, expression)?;
                        copy_work::reserve_slots(self, bindings, 1)?;
                        copy_work::reserve_slots(self, output, 1 + usize::from(flatten))?;
                        let pattern = if flatten {
                            list(vec![s(&name), core_form("...")])
                        } else {
                            s(&name)
                        };
                        bindings.push(list(vec![
                            pattern,
                            expression.try_copy(&self.expansion.cancellation)?,
                        ]));
                        output.push(s(&name));
                        if flatten {
                            output.push(core_form("..."));
                        }
                    }
                    return Ok(());
                }
                next_level -= 1;
                start = 1;
            }
            Some("quasisyntax") => {
                if tail.is_some() || items.len() != 2 {
                    return Err(error("quasisyntax requires one operand"));
                }
                next_level += 1;
                start = 1;
            }
            _ => {}
        }
        let mut children = Vec::new();
        if start != 0 {
            copy_work::datum(self, &items[0])?;
            copy_work::reserve_slots(self, &mut children, 1)?;
            children.push(items[0].try_copy(&self.expansion.cancellation)?);
        }
        let mut result_tail = None;
        for (index, item) in items.iter().enumerate().skip(start) {
            // A list's canonical representation can contain an unquote in its cdr.
            if !vector
                && start == 0
                && index > 0
                && matches!(
                    self.keyword_ref(item),
                    Some("unsyntax" | "unsyntax-splicing" | "quasisyntax")
                )
            {
                copy_work::forms(self, &items[index..], tail)?;
                let rest = Datum::List(
                    Datum::copy_items(&items[index..], &self.expansion.cancellation)?,
                    tail.map(|datum| boxed_node(datum.try_copy(&self.expansion.cancellation)?))
                        .transpose()?,
                    datum.source().cloned(),
                );
                result_tail = Some(boxed_node(self.quasisyntax_single(
                    &rest,
                    level,
                    depth + 1,
                    bindings,
                )?)?);
                break;
            }
            self.quasisyntax_parts(item, next_level, depth + 1, true, bindings, &mut children)?;
        }
        if result_tail.is_none() {
            if let Some(tail) = tail {
                result_tail = Some(boxed_node(self.quasisyntax_single(
                    tail,
                    level,
                    depth + 1,
                    bindings,
                )?)?);
            }
        }
        copy_work::reserve_slots(self, output, 1)?;
        output.push(if vector {
            Datum::Vector(children, datum.source().cloned())
        } else {
            Datum::List(children, result_tail, datum.source().cloned())
        });
        Ok(())
    }
    pub(super) fn pattern_dimension(&self, name: &str) -> Option<usize> {
        let (slot, dimension) = self
            .pattern_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))?;
        if self.slot_ref(name) == slot
            && !matches!(
                self.scoped_binding_ref(name, None),
                ResolvedBinding::Macro(_)
            )
        {
            Some(*dimension)
        } else {
            None
        }
    }
    fn pattern(
        &mut self,
        d: &Datum,
        literals: &NameTable<Wrapped>,
        dimensions: &mut NameTable<usize>,
        level: usize,
        nesting: usize,
    ) -> Result<Pattern> {
        self.expansion_tick()?;
        if nesting > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Syntax pattern depth exceeded",
            ));
        }
        if let Some(name) = d.as_symbol() {
            if self.keyword_ref(d) == Some("_") {
                return Ok(Pattern::Any);
            }
            if let Some(literal) = literals.get(name) {
                copy_work::datum(self, &literal.datum)?;
                self.reserve_wrapper_nodes(1)?;
                return Ok(Pattern::Literal(boxed_node(literal.clone())?));
            }
            if self.keyword_ref(d) == Some("...") {
                return Err(invalid("Misplaced pattern ellipsis"));
            }
            if dimensions.contains_key(name) {
                return Err(invalid("Duplicate pattern variable"));
            }
            copy_work::entry(self, name)?;
            copy_work::text(self, name)?;
            let variable = crate::syntax::identifier_text(name)?;
            dimensions.try_set(
                crate::syntax::identifier_text(name)?,
                level,
                "Cannot allocate syntax-case pattern dimensions",
            )?;
            return Ok(Pattern::Variable(variable));
        }
        Ok(match d {
            Datum::List(items, tail, _) => Pattern::List(
                self.pattern_sequence(items, literals, dimensions, level, nesting + 1)?,
                tail.as_deref()
                    .map(|d| self.pattern(d, literals, dimensions, level, nesting + 1))
                    .transpose()?
                    .map(boxed_node)
                    .transpose()?,
            ),
            Datum::Vector(items, _) => Pattern::Vector(self.pattern_sequence(
                items,
                literals,
                dimensions,
                level,
                nesting + 1,
            )?),
            _ => {
                copy_work::datum(self, d)?;
                Pattern::Constant(d.runtime()?)
            }
        })
    }
    fn pattern_sequence(
        &mut self,
        items: &[Datum],
        literals: &NameTable<Wrapped>,
        dimensions: &mut NameTable<usize>,
        level: usize,
        nesting: usize,
    ) -> Result<Vec<(Pattern, bool)>> {
        let mut out = Vec::new();
        let mut i = 0;
        let mut repeated = false;
        while i < items.len() {
            let repeat = items
                .get(i + 1)
                .is_some_and(|d| self.keyword_ref(d) == Some("..."));
            if repeat && repeated {
                return Err(invalid(
                    "Only one repeated subpattern is permitted in a sequence",
                ));
            }
            repeated |= repeat;
            copy_work::reserve_slots(self, &mut out, 1)?;
            out.push((
                self.pattern(
                    &items[i],
                    literals,
                    dimensions,
                    level + usize::from(repeat),
                    nesting,
                )?,
                repeat,
            ));
            i += 1 + usize::from(repeat);
        }
        Ok(out)
    }
    pub(super) fn syntax_case(&mut self, args: &[Datum]) -> Result<Datum> {
        if args.len() < 2 {
            return Err(invalid("syntax-case requires input and literals"));
        }
        let mut literals = NameTable::new();
        let literal_list = args[1]
            .proper()
            .map_err(|_| invalid("Expected syntax literal list"))?;
        if !literal_list.is_empty() {
            let context = self
                .syntax_context()?
                .shared(self.expansion.budget.as_ref())?;
            for d in literal_list {
                let name = d
                    .as_symbol()
                    .ok_or_else(|| invalid("Expected literal identifier"))?;
                if matches!(self.keyword_ref(d), Some("_" | "...")) {
                    return Err(invalid("Invalid literal identifier"));
                }
                copy_work::entry(self, name)?;
                copy_work::datum(self, d)?;
                literals.try_set(
                    crate::syntax::identifier_text(name)?,
                    Wrapped {
                        datum: crate::syntax::share(self.syntax_datum(d, 0)?)?,
                        context: context.clone(),
                    },
                    "Cannot allocate syntax-case literal table",
                )?;
            }
        }
        self.reserve_wrapper_nodes(6)?;
        let input = self.fresh_syntax_key()?;
        let mut next = Self::intrinsic(
            "syntax-violation",
            vec![
                Datum::Boolean(false, None),
                Datum::Literal(
                    RuntimeDatum::String("No matching syntax-case clause".into()),
                    None,
                ),
                s(&input),
            ],
        );
        for clause in args[2..].iter().rev() {
            let parts = clause
                .proper()
                .map_err(|_| invalid("Expected syntax-case clause"))?;
            if !(2..=3).contains(&parts.len()) {
                return Err(invalid(
                    "syntax-case clause requires pattern, optional fender, and result",
                ));
            }
            let mut dimensions = NameTable::new();
            let pattern = self.pattern(&parts[0], &literals, &mut dimensions, 0, 0)?;
            // 每个捕获变量生成一个运行时绑定以及一个同名的模式表项。
            let mut variables = Vec::new();
            copy_work::reserve_slots(self, &mut variables, dimensions.len())?;
            variables.extend(dimensions);
            let mut plan_names = Vec::new();
            copy_work::reserve_slots(self, &mut plan_names, variables.len())?;
            for (name, _) in &variables {
                copy_work::text(self, name)?;
                plan_names.push(crate::syntax::identifier_text(name)?);
            }
            // 生成的 let、lambda、if、匹配调用及其列表槽位。分支结果、守卫和名字另计。
            self.reserve_wrapper_nodes(32)?;
            copy_work::forms(self, &parts[1..], None)?;
            let plan = Datum::SyntaxPlan(crate::syntax::share(Plan::Pattern {
                pattern,
                variables: plan_names,
            })?);
            let captures = self.fresh_syntax_key()?;
            let fallback = self.fresh_syntax_key()?;
            let expression = if parts.len() == 3 {
                list(vec![
                    core_form("if"),
                    parts[1].try_copy(&self.expansion.cancellation)?,
                    parts[2].try_copy(&self.expansion.cancellation)?,
                    list(vec![s(&fallback)]),
                ])
            } else {
                parts[1].try_copy(&self.expansion.cancellation)?
            };
            let mut bindings = Vec::new();
            copy_work::reserve_slots(self, &mut bindings, variables.len())?;
            for (index, (name, _)) in variables.iter().enumerate() {
                self.reserve_wrapper_nodes(6)?;
                copy_work::text(self, name)?;
                bindings.push(list(vec![
                    s(name),
                    Self::intrinsic(
                        "list-ref",
                        vec![
                            s(&captures),
                            Datum::Literal(
                                RuntimeDatum::Number(crate::Number::integer(index as i64)),
                                None,
                            ),
                        ],
                    ),
                ]));
            }
            let expression = Datum::PatternBody(crate::syntax::share(Body {
                variables,
                expression,
            })?);
            let matched = list(vec![core_form("let"), list(bindings), expression]);
            let test = list(vec![
                core_form("if"),
                s(&captures),
                matched,
                list(vec![s(&fallback)]),
            ]);
            let capture = list(vec![
                core_form("let"),
                list(vec![list(vec![
                    s(&captures),
                    Self::intrinsic("%syntax-match", vec![plan, s(&input)]),
                ])]),
                test,
            ]);
            next = list(vec![
                core_form("let"),
                list(vec![list(vec![
                    s(&fallback),
                    list(vec![core_form("lambda"), list(Vec::new()), next]),
                ])]),
                capture,
            ]);
        }
        copy_work::datum(self, &args[0])?;
        self.reserve_wrapper_nodes(6)?;
        Ok(list(vec![
            core_form("let"),
            list(vec![list(vec![
                s(&input),
                args[0].try_copy(&self.expansion.cancellation)?,
            ])]),
            next,
        ]))
    }
    pub(super) fn with_syntax(&mut self, args: &[Datum]) -> Result<Datum> {
        if args.len() < 2 {
            return Err(invalid("with-syntax requires bindings and body"));
        }
        let mut patterns = Vec::new();
        let mut inputs = Vec::new();
        for binding in args[0]
            .proper()
            .map_err(|_| invalid("Expected with-syntax bindings"))?
        {
            let pair = binding
                .proper()
                .map_err(|_| invalid("Expected with-syntax binding"))?;
            if pair.len() != 2 {
                return Err(invalid(
                    "with-syntax binding requires pattern and expression",
                ));
            }
            copy_work::forms(self, pair, None)?;
            copy_work::reserve_slots(self, &mut patterns, 1)?;
            copy_work::reserve_slots(self, &mut inputs, 1)?;
            patterns.push(pair[0].try_copy(&self.expansion.cancellation)?);
            inputs.push(pair[1].try_copy(&self.expansion.cancellation)?);
        }
        copy_work::forms(self, &args[1..], None)?;
        self.reserve_wrapper_nodes(8)?;
        let mut body = vec![core_form("let"), list(Vec::new())];
        copy_work::reserve_slots(self, &mut body, args.len() - 1)?;
        Datum::extend_copies(&mut body, &args[1..], &self.expansion.cancellation)?;
        self.syntax_case(&[
            Self::intrinsic("list", inputs),
            list(Vec::new()),
            list(vec![list(patterns), list(body)]),
        ])
    }
    pub(super) fn syntax_template(&mut self, d: &Datum) -> Result<Datum> {
        let mut state = TemplateState::default();
        let template = self.template(d, &mut state, 0, false, 0)?;
        let variables = state.variables;
        let mut args = vec![Datum::SyntaxPlan(crate::syntax::share(Plan::Template(
            template,
        ))?)];
        copy_work::reserve_slots(self, &mut args, variables.len())?;
        for (name, _) in variables {
            self.reserve_wrapper_nodes(1)?;
            let slot = self.slot(&name);
            copy_work::text(self, &slot)?;
            args.push(Datum::Identifier(boxed_node(Identifier {
                name,
                key: self.fresh_syntax_key()?,
                binding: IdentifierBinding::Runtime(slot),
                reference: None,
                definition: None,
                source: None,
            })?));
        }
        Ok(Self::intrinsic("%syntax-render", args))
    }
    fn template_context(
        &self,
        d: &Datum,
        state: &mut TemplateState,
    ) -> Result<triomphe::Arc<crate::syntax::Context>> {
        self.expansion.cancellation.check()?;
        if let Datum::Identifier(id) = d {
            if let Some(reference) = &id.reference {
                return Ok(reference.context.clone());
            }
        }
        if !self.introductions.is_empty() {
            return self
                .syntax_context_for(d)?
                .shared(self.expansion.budget.as_ref());
        }
        // Template recursion only reads the lexical environment. Introduced bindings above
        // depend on the particular datum; plain nodes all see the same context.
        if let Some(context) = &state.context {
            return Ok(context.clone());
        }
        let context = self
            .syntax_context()?
            .shared(self.expansion.budget.as_ref())?;
        state.context = Some(context.clone());
        Ok(context)
    }
    fn template(
        &mut self,
        d: &Datum,
        state: &mut TemplateState,
        level: usize,
        escaped: bool,
        nesting: usize,
    ) -> Result<Template> {
        self.expansion_tick()?;
        if nesting > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Syntax template depth exceeded",
            ));
        }
        if let Some(name) = d.as_symbol() {
            if let Some(dimension) = self.pattern_dimension(name) {
                if dimension > level {
                    return Err(invalid("Pattern variable outside its repetition dimension"));
                }
                let variables = &mut state.variables;
                let index = variables
                    .iter()
                    .position(|(n, _)| n == name)
                    .unwrap_or_else(|| {
                        variables.push((name.into(), dimension));
                        variables.len() - 1
                    });
                return Ok(Template::Variable {
                    index,
                    axes: level - dimension..level,
                });
            }
            if !escaped && self.keyword_ref(d) == Some("...") {
                return Err(invalid("Misplaced template ellipsis"));
            }
        }
        let (items, tail, vector) = match d {
            Datum::List(items, tail, _) => (items.as_slice(), tail.as_deref(), false),
            Datum::Vector(items, _) => (items.as_slice(), None, true),
            _ => {
                copy_work::datum(self, d)?;
                return Ok(Template::Constant(boxed_node(Wrapped {
                    datum: crate::syntax::share(self.syntax_datum(d, 0)?)?,
                    context: self.template_context(d, state)?,
                })?));
            }
        };
        if !escaped
            && !vector
            && items
                .first()
                .is_some_and(|d| self.keyword_ref(d) == Some("..."))
        {
            if items.len() != 2 || tail.is_some() {
                return Err(invalid("Ellipsis escape requires one template"));
            }
            return self.template(&items[1], state, level, true, nesting + 1);
        }
        let mut out = Vec::new();
        let mut i = 0;
        let mut variable_prefix = 0;
        while i < items.len() {
            let repeats = self.template_repetitions(&items[i + 1..], escaped, |d| {
                self.keyword_ref(d) == Some("...")
            })?;
            let template =
                self.template(&items[i], state, level + repeats, escaped, nesting + 1)?;
            for axis in level..level + repeats {
                if !template.drives(axis, &self.expansion.cancellation)? {
                    return Err(invalid(
                        "Template ellipsis has no repeated pattern variable",
                    ));
                }
            }
            if template.dynamic() {
                variable_prefix = out.len() + 1;
            }
            copy_work::reserve_slots(self, &mut out, 1)?;
            out.push((template, repeats));
            i += 1 + repeats;
        }
        let mut tail = tail
            .map(|d| self.template(d, state, level, escaped, nesting + 1))
            .transpose()?
            .map(boxed_node)
            .transpose()?;
        let variable_tail = tail.as_ref().is_some_and(|t| t.dynamic());
        let constant = variable_prefix == 0 && !variable_tail;
        // 列表的最长常量 cdr 与独立常量模板使用相同的定义处词法上下文。
        if constant || (!vector && !variable_tail && variable_prefix < out.len()) {
            let mut items = Vec::new();
            copy_work::reserve_slots(self, &mut items, out.len() - variable_prefix)?;
            items.extend(
                out.drain(variable_prefix..)
                    .map(|(t, _)| t.into_constant_datum()),
            );
            let datum = if vector {
                Datum::Vector(items, d.source().cloned())
            } else {
                Datum::List(
                    items,
                    tail.take()
                        .map(|t| boxed_node(t.into_constant_datum()))
                        .transpose()?,
                    d.source().cloned(),
                )
            };
            let suffix = Template::Constant(boxed_node(Wrapped {
                datum: crate::syntax::share(datum)?,
                context: self.template_context(d, state)?,
            })?);
            if constant {
                return Ok(suffix);
            }
            tail = Some(boxed_node(suffix)?);
        }
        Ok(if vector {
            Template::Vector(out, d.source().cloned())
        } else {
            Template::List(out, tail, d.source().cloned())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{ErrorKind, Vm};
    use alloc::{format, vec::Vec};

    #[test]
    fn syntax_case_reverse_order_literals_and_dimensions_cross_pages() {
        let mut vm = Vm::default();
        for width in [31, 32, 33, 65] {
            let words = |prefix: &str| {
                (0..width)
                    .rev()
                    .map(|i| format!("{prefix}{i:03}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let literals = words("lit");
            let names = words("var");
            let values = words("item");
            let program = format!(
                "(syntax-case #'({literals} {values}) ({literals})
                  (({literals} {names}) (syntax->datum #'({names})))
                  (_ #f))"
            );
            assert_eq!(vm.eval(&program).unwrap().values, [format!("({values})")]);
        }
    }

    #[test]
    fn syntax_case_duplicate_after_page_split_recovers() {
        let mut vm = Vm::default();
        let pattern = (0..65)
            .rev()
            .map(|i| format!("v{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let program = format!("(syntax-case #'() () (({pattern} v64) #f))");
        let err = vm.eval(&program).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Syntax);
        assert!(err.message.contains("Duplicate pattern variable"));
        assert_eq!(
            vm.eval("(syntax-case #'(42) () ((x) (syntax->datum #'x)))")
                .unwrap()
                .values,
            ["42"]
        );
    }
}
