use super::{Compiler, Datum, DefinitionReference, Identifier, IdentifierBinding};
use crate::{Error, ErrorKind, Result};
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};

#[path = "capture_copy_work.rs"]
pub(super) mod copy_work;

#[derive(Debug)]
enum Pattern {
    Any,
    Variable(String),
    Literal(Datum),
    Constant(crate::Datum),
    List(Vec<(Pattern, bool)>, Option<Box<Pattern>>),
    Vector(Vec<(Pattern, bool)>),
}
#[derive(Clone, Copy, Debug)]
enum Input<'a> {
    Datum(&'a Datum),
    Remainder(&'a [Datum], Option<&'a Datum>),
}
impl<'a> From<&'a Datum> for Input<'a> {
    fn from(value: &'a Datum) -> Self {
        Self::Datum(value)
    }
}
impl Input<'_> {
    fn copy(self, c: &Compiler<'_>) -> Result<Datum> {
        match self {
            Self::Datum(d) => {
                copy_work::datum(c, d)?;
                d.try_copy(&c.expansion.cancellation)
            }
            Self::Remainder(items, tail) => {
                copy_work::forms(c, items, tail)?;
                Datum::copy_list_tail(items, tail, &c.expansion.cancellation)
            }
        }
    }
}
#[derive(Clone, Debug)]
enum Capture<'a> {
    One(Input<'a>),
    Many(Vec<Capture<'a>>),
}
impl Pattern {
    fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<crate::heap::Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        scan.visit()?;
        match self {
            Self::Literal(datum) => datum.trace_roots(out, scan)?,
            Self::List(items, tail) => {
                for (item, _) in items {
                    item.roots(out, scan)?;
                }
                if let Some(tail) = tail {
                    tail.roots(out, scan)?;
                }
            }
            Self::Vector(items) => {
                for (item, _) in items {
                    item.roots(out, scan)?;
                }
            }
            Self::Any | Self::Variable(_) | Self::Constant(_) => {}
        }
        Ok(())
    }
}
type Captures<'a> = BTreeMap<&'a str, Capture<'a>>;
struct TemplateState<'a> {
    rule: &'a Rule,
    captures: &'a Captures<'a>,
    path: Vec<usize>,
    introduced: BTreeMap<String, String>,
}
#[derive(Debug)]
struct Rule {
    pattern: Pattern,
    template: Datum,
    dimensions: BTreeMap<String, usize>,
}
impl Rule {
    fn with_template(
        c: &Compiler<'_>,
        pattern: Pattern,
        template: &Datum,
        dimensions: BTreeMap<String, usize>,
    ) -> Result<Self> {
        copy_work::datum(c, template)?;
        Ok(Self {
            pattern,
            template: template.try_copy(&c.expansion.cancellation)?,
            dimensions,
        })
    }
}
#[derive(Debug)]
pub(crate) struct Transformer {
    pub(super) source: Option<crate::SourceSpan>,
    rules: Vec<Rule>,
    getter: Option<Rule>,
    setter: Option<Rule>,
    enumeration: Option<(Vec<String>, Option<String>)>,
    definitions: BTreeMap<String, IdentifierBinding>,
    definition_references: BTreeMap<String, DefinitionReference>,
    definition_context: triomphe::Arc<crate::syntax::Context>,
    ellipsis: Vec<String>,
    procedure: Option<(String, bool)>,
}
fn syntax(message: &str) -> Error {
    Error::try_message(ErrorKind::Syntax, message)
}
const GENERATED_KEY_BYTES: u64 = "\0generated/".len() as u64 + usize::MAX.ilog10() as u64 + 1;
impl Compiler<'_> {
    pub(super) fn template_repetitions(
        &self,
        following: &[Datum],
        escaped: bool,
        is_ellipsis: impl Fn(&Datum) -> bool,
    ) -> Result<usize> {
        if escaped {
            return Ok(0);
        }
        let mut count = 0;
        for datum in following {
            if !is_ellipsis(datum) {
                break;
            }
            count += 1;
            if count % 64 == 0 {
                self.expansion.cancellation.check()?;
            }
        }
        Ok(count)
    }

    pub(super) fn fresh_syntax_key(&mut self) -> Result<String> {
        let mut cursor = self.fresh;
        let key = match self.reserve_generated_key(&mut cursor) {
            Ok(key) => key,
            Err(error) => {
                self.fresh = cursor;
                return Err(error);
            }
        };
        self.identifiers
            .insert_owned(Self::copy_mark_text(&key)?, ())?;
        self.fresh = cursor;
        Ok(key)
    }
    pub(super) fn reserve_generated_key(&self, cursor: &mut usize) -> Result<String> {
        loop {
            copy_work::charge(self, 32 + GENERATED_KEY_BYTES, GENERATED_KEY_BYTES)?;
            if *cursor == usize::MAX {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Template identifier space exhausted",
                ));
            }
            let candidate = Self::fresh_candidate(cursor)?;
            if self.identifiers.get(&candidate).is_none() {
                copy_work::entry(self, &candidate)?;
                return Ok(candidate);
            }
        }
    }
    pub(super) fn expansion_tick(&mut self) -> Result<()> {
        self.expansion.cancellation.check()?;
        if let Some(budget) = &self.expansion.budget {
            budget.work(1)?;
        }
        self.expansion_work = self.expansion_work.saturating_add(1);
        if self.expansion_work > self.limits.syntax_nodes {
            Err(Error::try_message(
                ErrorKind::Restriction,
                "Macro expansion work limit exceeded",
            ))
        } else {
            Ok(())
        }
    }
}
fn pattern(
    c: &mut Compiler<'_>,
    datum: &Datum,
    literals: &BTreeMap<String, Datum>,
    dimensions: &mut BTreeMap<String, usize>,
    depth: usize,
    nesting: usize,
    head: bool,
) -> Result<Pattern> {
    c.expansion_tick()?;
    if nesting > c.limits.syntax_depth {
        return Err(Error::try_message(
            ErrorKind::Resource,
            "Pattern nesting limit exceeded",
        ));
    }
    if let Some(name) = datum.as_symbol() {
        if head || c.keyword_ref(datum) == Some("_") {
            return Ok(Pattern::Any);
        }
        if let Some(binding) = literals.get(name) {
            copy_work::datum(c, binding)?;
            return Ok(Pattern::Literal(
                binding.try_copy(&c.expansion.cancellation)?,
            ));
        }
        if c.keyword_ref(datum) == Some("...") {
            return Err(syntax("Misplaced ellipsis in pattern"));
        }
        if dimensions.contains_key(name) {
            return Err(syntax("Duplicate pattern variable"));
        }
        copy_work::entry(c, name)?;
        copy_work::text(c, name)?;
        dimensions.insert(name.into(), depth);
        return Ok(Pattern::Variable(name.into()));
    }
    match datum {
        Datum::List(xs, tail, _) => {
            let elements = pattern_sequence(c, xs, literals, dimensions, depth, nesting + 1, head)?;
            let tail = if let Some(tail) = tail {
                let item = pattern(c, tail, literals, dimensions, depth, nesting + 1, false)?;
                copy_work::charge(c, core::mem::size_of::<Pattern>() as u64, 1)?;
                Some(
                    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(item).map_err(
                        |_| Error::allocation_failed("Cannot allocate syntax pattern tail"),
                    )?,
                )
            } else {
                None
            };
            Ok(Pattern::List(elements, tail))
        }
        Datum::Vector(xs, _) => Ok(Pattern::Vector(pattern_sequence(
            c,
            xs,
            literals,
            dimensions,
            depth,
            nesting + 1,
            false,
        )?)),
        _ => {
            copy_work::datum(c, datum)?;
            Ok(Pattern::Constant(datum.runtime()?))
        }
    }
}
fn pattern_sequence(
    c: &mut Compiler<'_>,
    xs: &[Datum],
    literals: &BTreeMap<String, Datum>,
    dimensions: &mut BTreeMap<String, usize>,
    depth: usize,
    nesting: usize,
    root: bool,
) -> Result<Vec<(Pattern, bool)>> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut repeated = false;
    while i < xs.len() {
        let repeat = xs
            .get(i + 1)
            .is_some_and(|d| c.keyword_ref(d) == Some("..."));
        if repeat && repeated {
            return Err(syntax(
                "Only one repeated subpattern is permitted in a sequence",
            ));
        }
        repeated |= repeat;
        let element = pattern(
            c,
            &xs[i],
            literals,
            dimensions,
            depth + usize::from(repeat),
            nesting,
            root && i == 0,
        )?;
        copy_work::reserve_slots(c, &mut out, 1)?;
        out.push((element, repeat));
        i += 1 + usize::from(repeat);
    }
    Ok(out)
}
fn variables<'a>(c: &Compiler<'_>, pattern: &'a Pattern, out: &mut Vec<&'a str>) -> Result<()> {
    copy_work::charge(c, 0, 1)?;
    match pattern {
        Pattern::Variable(name) => {
            copy_work::reserve_slots(c, out, 1)?;
            out.push(name);
        }
        Pattern::List(xs, tail) => {
            for (p, _) in xs {
                variables(c, p, out)?;
            }
            if let Some(p) = tail {
                variables(c, p, out)?;
            }
        }
        Pattern::Vector(xs) => {
            for (p, _) in xs {
                variables(c, p, out)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn matches<'a>(
    c: &mut Compiler<'_>,
    pattern: &'a Pattern,
    input: impl Into<Input<'a>>,
    captures: &mut Captures<'a>,
) -> Result<bool> {
    c.expansion_tick()?;
    let input = input.into();
    match pattern {
        Pattern::Any => Ok(true),
        Pattern::Variable(name) => {
            copy_work::entry(c, name)?;
            captures.insert(name, Capture::One(input));
            Ok(true)
        }
        Pattern::Literal(binding) => {
            let Input::Datum(datum) = input else {
                return Ok(false);
            };
            c.remember_expansion_use(datum)?;
            Ok(datum.as_symbol().is_some()
                && c.identifier_binding_ref(datum) == c.identifier_binding_ref(binding))
        }
        Pattern::Constant(expected) => {
            let list;
            let datum = match input {
                Input::Datum(d) => d,
                Input::Remainder(_, _) => {
                    list = input.copy(c)?;
                    &list
                }
            };
            copy_work::datum(c, datum)?;
            Ok(datum.runtime().is_ok_and(|actual| actual == *expected))
        }
        Pattern::List(pattern, tail) => {
            let (xs, rest) = match input {
                Input::Datum(Datum::List(xs, rest, _)) => (xs.as_slice(), rest.as_deref()),
                Input::Remainder(xs, rest) => (xs, rest),
                _ => return Ok(false),
            };
            sequence_match(c, pattern, tail.as_deref(), xs, rest, captures)
        }
        Pattern::Vector(pattern) => {
            let Input::Datum(Datum::Vector(xs, _)) = input else {
                return Ok(false);
            };
            sequence_match(c, pattern, None, xs, None, captures)
        }
    }
}
fn sequence_match<'a>(
    c: &mut Compiler<'_>,
    mut patterns: &'a [(Pattern, bool)],
    tail: Option<&'a Pattern>,
    mut xs: &'a [Datum],
    rest: Option<&'a Datum>,
    captures: &mut Captures<'a>,
) -> Result<bool> {
    let first = loop {
        c.expansion_tick()?;
        let Some(((item, repeat), remaining)) = patterns.split_first() else {
            return if let Some(tail) = tail {
                let remainder = match (xs, rest) {
                    ([], Some(d)) => Input::Datum(d),
                    _ => Input::Remainder(xs, rest),
                };
                matches(c, tail, remainder, captures)
            } else {
                Ok(xs.is_empty() && rest.is_none())
            };
        };
        if *repeat {
            break item;
        }
        let Some((datum, remaining_input)) = xs.split_first() else {
            return Ok(false);
        };
        if !matches(c, item, datum, captures)? {
            return Ok(false);
        }
        patterns = remaining;
        xs = remaining_input;
    };
    // The dotted tail matches the final cdr. Each suffix pattern consumes one pair.
    let suffix = &patterns[1..];
    let Some(count) = xs.len().checked_sub(suffix.len()) else {
        return Ok(false);
    };
    let mut names = Vec::new();
    variables(c, first, &mut names)?;
    let mut repeated = BTreeMap::new();
    for &name in &names {
        copy_work::entry(c, name)?;
        repeated.insert(name, Vec::new());
    }
    for datum in &xs[..count] {
        let mut item = Captures::new();
        if !matches(c, first, datum, &mut item)? {
            return Ok(false);
        }
        for &name in &names {
            let items = repeated.get_mut(name).unwrap();
            copy_work::reserve_slots(c, items, 1)?;
            items.push(
                item.remove(name)
                    .ok_or_else(|| syntax("Missing repetition capture"))?,
            );
        }
    }
    if !sequence_match(c, suffix, tail, &xs[count..], rest, captures)? {
        return Ok(false);
    }
    for (name, items) in repeated {
        copy_work::entry(c, name)?;
        captures.insert(name, Capture::Many(items));
    }
    Ok(true)
}
fn collect_identifiers(
    c: &Compiler<'_>,
    d: &Datum,
    definitions: &mut BTreeMap<String, IdentifierBinding>,
    ellipsis: &mut Vec<String>,
) -> Result<()> {
    copy_work::charge(c, 0, 1)?;
    if let Some(name) = d.as_symbol() {
        copy_work::charge(c, 0, name.len() as u64)?;
        if !definitions.contains_key(name) {
            copy_work::entry(c, name)?;
            definitions.insert(
                crate::syntax::identifier_text(name)?,
                c.owned_syntax_binding(d)?,
            );
        }
        if c.keyword_ref(d) == Some("...") {
            let mut seen = false;
            for key in ellipsis.iter() {
                copy_work::charge(
                    c,
                    0,
                    if key.len() == name.len() {
                        (name.len() as u64).saturating_add(1)
                    } else {
                        1
                    },
                )?;
                if key == name {
                    seen = true;
                    break;
                }
            }
            if !seen {
                copy_work::text(c, name)?;
                copy_work::reserve_slots(c, ellipsis, 1)?;
                ellipsis.push(crate::syntax::identifier_text(name)?);
            }
        }
    }
    match d {
        Datum::List(xs, tail, _) => {
            for d in xs {
                collect_identifiers(c, d, definitions, ellipsis)?;
            }
            if let Some(d) = tail {
                collect_identifiers(c, d, definitions, ellipsis)?;
            }
        }
        Datum::Vector(xs, _) => {
            for d in xs {
                collect_identifiers(c, d, definitions, ellipsis)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn template_references(
    c: &Compiler<'_>,
    forms: &[Datum],
) -> Result<BTreeMap<String, DefinitionReference>> {
    fn visit(
        c: &Compiler<'_>,
        datum: &Datum,
        out: &mut BTreeMap<String, DefinitionReference>,
    ) -> Result<()> {
        copy_work::charge(c, 0, 1)?;
        if let Some(key) = datum.as_symbol() {
            copy_work::charge(c, 0, key.len() as u64)?;
            if !out.contains_key(key) {
                if let Some(reference) = c.definition_reference(datum)? {
                    copy_work::entry(c, key)?;
                    out.insert(crate::syntax::identifier_text(key)?, reference);
                }
            }
        }
        match datum {
            Datum::List(items, tail, _) => {
                for item in items {
                    visit(c, item, out)?;
                }
                if let Some(tail) = tail {
                    visit(c, tail, out)?;
                }
            }
            Datum::Vector(items, _) => {
                for item in items {
                    visit(c, item, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    for form in forms {
        visit(c, form, &mut out)?;
    }
    Ok(out)
}
impl super::MacroSlots {
    pub(super) fn freeze_runtime_bindings(
        &self,
        root: usize,
        realm: &mut super::Realm,
        expansion: &super::Expansion,
    ) -> Result<()> {
        let mut seen = super::OrderedBindings::default();
        let mut frames = Vec::new();
        let mut enter = |id: usize, frames: &mut Vec<_>| -> Result<()> {
            if seen.get(&id).is_some() {
                return Ok(());
            }
            let transformer = self.get(id).and_then(Option::as_deref).ok_or_else(|| {
                Error::try_message(ErrorKind::Library, "Uninitialized exported macro")
            })?;
            expansion.reserve_binding_entry(0, size_of::<super::Node<usize, ()>>())?;
            seen.insert_owned(id, ())?;
            expansion.reserve_frame(frames)?;
            frames.push(transformer.definitions.values());
            Ok(())
        };

        expansion.cancellation.check()?;
        enter(root, &mut frames)?;
        while let Some(frame) = frames.last_mut() {
            expansion.cancellation.check()?;
            match frame.next() {
                Some(IdentifierBinding::Runtime(slot)) => realm.freeze_name(slot, expansion)?,
                Some(IdentifierBinding::Macro(id)) => enter(*id, &mut frames)?,
                Some(_) => {}
                None => {
                    frames.pop();
                }
            }
        }
        Ok(())
    }
}

impl Transformer {
    pub(super) fn into_shared(self) -> Result<triomphe::Arc<Self>> {
        triomphe::Arc::try_new(self)
            .map_err(|_| Error::allocation_failed("Cannot allocate shared transformer"))
    }

    pub(crate) fn roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<crate::heap::Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        for rule in self
            .rules
            .iter()
            .chain(self.getter.iter())
            .chain(self.setter.iter())
        {
            rule.pattern.roots(out, scan)?;
            rule.template.trace_roots(out, scan)?;
        }
        Ok(())
    }
    pub(super) fn parse(c: &mut Compiler<'_>, source: &Datum) -> Result<triomphe::Arc<Self>> {
        let xs = match source.proper() {
            Ok(xs) => xs,
            Err(_) => return c.procedural_transformer(source),
        };
        if let Some(head) = xs.first() {
            if matches!(
                c.keyword_ref(head),
                Some("identifier-syntax" | "syntax-rules")
            ) {
                c.remember_expansion_use(head)?;
            }
        }
        if xs.first().and_then(|d| c.keyword_ref(d)) == Some("identifier-syntax") {
            return Self::identifier(c, source, xs)?.into_shared();
        }
        if xs.first().and_then(|d| c.keyword_ref(d)) != Some("syntax-rules") {
            return c.procedural_transformer(source);
        }
        if xs.len() < 2 {
            return Err(syntax("syntax-rules requires literal list"));
        }
        let mut literals = BTreeMap::new();
        for literal in xs[1].proper()? {
            let name = literal
                .as_symbol()
                .ok_or_else(|| syntax("Expected literal identifier"))?;
            if matches!(c.keyword_ref(literal), Some("_" | "...")) {
                return Err(syntax("Invalid literal identifier"));
            }
            let mut captured = c.syntax_datum(literal, 0)?;
            copy_work::entry(c, name)?;
            if let Datum::Identifier(id) = &mut captured {
                id.key = c.fresh_syntax_key()?;
            }
            literals.insert(name.into(), captured);
        }
        let mut rules = Vec::new();
        let mut definitions = BTreeMap::new();
        let mut ellipsis = Vec::new();
        for rule in &xs[2..] {
            let parts = rule.proper()?;
            if parts.len() != 2 {
                return Err(syntax("Rule requires pattern and template"));
            }
            let Datum::List(elements, _, _) = &parts[0] else {
                return Err(syntax("Transformer pattern requires a macro name"));
            };
            if elements.first().and_then(Datum::as_symbol).is_none() {
                return Err(syntax("Pattern head must be identifier"));
            }
            let mut dimensions = BTreeMap::new();
            let pattern = pattern(c, &parts[0], &literals, &mut dimensions, 0, 0, true)?;
            collect_identifiers(c, &parts[1], &mut definitions, &mut ellipsis)?;
            copy_work::reserve_slots(c, &mut rules, 1)?;
            rules.push(Rule::with_template(c, pattern, &parts[1], dimensions)?);
        }
        let transformer = Self {
            source: c.datum_location(source),
            rules,
            getter: None,
            setter: None,
            enumeration: None,
            definitions,
            definition_references: template_references(c, &xs[2..])?,
            definition_context: crate::syntax::share(c.syntax_context_for(source)?)?,
            ellipsis,
            procedure: None,
        };
        for rule in &transformer.rules {
            transformer.validate(c, &rule.template, &rule.dimensions, 0, false, 0)?;
        }
        transformer.into_shared()
    }
    fn identifier(c: &mut Compiler<'_>, source: &Datum, xs: &[Datum]) -> Result<Self> {
        let mut getter_dimensions = BTreeMap::new();
        let mut getter_pattern = Pattern::Any;
        let (template, setter) = match xs.len() {
            2 => (&xs[1], None),
            3 => {
                let get = xs[1].proper()?;
                let set = xs[2].proper()?;
                if get.len() != 2 || get[0].as_symbol().is_none() || set.len() != 2 {
                    return Err(super::error("Invalid identifier-syntax clauses"));
                }
                let assignment = set[0].proper()?;
                if assignment.len() != 3
                    || c.keyword(&assignment[0]).as_deref() != Some("set!")
                    || assignment[1].as_symbol().is_none()
                {
                    return Err(super::error("Invalid identifier-syntax assignment pattern"));
                }
                let mut dimensions = BTreeMap::new();
                getter_pattern = pattern(
                    c,
                    &get[0],
                    &BTreeMap::new(),
                    &mut getter_dimensions,
                    0,
                    0,
                    false,
                )?;
                let target = pattern(
                    c,
                    &assignment[1],
                    &BTreeMap::new(),
                    &mut dimensions,
                    0,
                    0,
                    false,
                )?;
                let value = pattern(
                    c,
                    &assignment[2],
                    &BTreeMap::new(),
                    &mut dimensions,
                    0,
                    0,
                    false,
                )?;
                let mut assignment = Vec::new();
                copy_work::reserve_slots(c, &mut assignment, 3)?;
                assignment.extend([(Pattern::Any, false), (target, false), (value, false)]);
                let setter =
                    Rule::with_template(c, Pattern::List(assignment, None), &set[1], dimensions)?;
                (&get[1], Some(setter))
            }
            _ => {
                return Err(super::error(
                    "identifier-syntax requires one or two clauses",
                ));
            }
        };
        let getter = Rule::with_template(c, getter_pattern, template, getter_dimensions)?;
        let mut definitions = BTreeMap::new();
        let mut ellipsis = Vec::new();
        collect_identifiers(c, template, &mut definitions, &mut ellipsis)?;
        if let Some(set) = &setter {
            collect_identifiers(c, &set.template, &mut definitions, &mut ellipsis)?;
        }
        let transformer = Self {
            source: c.datum_location(source),
            rules: Vec::new(),
            getter: Some(getter),
            setter,
            enumeration: None,
            definitions,
            definition_references: template_references(c, &xs[1..])?,
            definition_context: crate::syntax::share(c.syntax_context_for(source)?)?,
            ellipsis,
            procedure: None,
        };
        for rule in transformer.getter.iter().chain(transformer.setter.iter()) {
            transformer.validate(c, &rule.template, &rule.dimensions, 0, false, 0)?;
        }
        Ok(transformer)
    }
    fn is_ellipsis(&self, d: &Datum) -> bool {
        d.as_symbol()
            .is_some_and(|name| self.ellipsis.iter().any(|key| key == name))
    }
    fn validate(
        &self,
        c: &mut Compiler<'_>,
        d: &Datum,
        dimensions: &BTreeMap<String, usize>,
        depth: usize,
        escaped: bool,
        nesting: usize,
    ) -> Result<()> {
        c.expansion_tick()?;
        if nesting > c.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Template nesting limit exceeded",
            ));
        }
        if let Some(name) = d.as_symbol() {
            if dimensions.get(name).is_some_and(|n| *n > depth) {
                return Err(syntax("Pattern variable requires more ellipses"));
            }
            if !escaped && self.is_ellipsis(d) {
                return Err(syntax("Misplaced template ellipsis"));
            }
        }
        let (xs, tail) = match d {
            Datum::List(xs, tail, _) => (xs.as_slice(), tail.as_deref()),
            Datum::Vector(xs, _) => (xs.as_slice(), None),
            _ => return Ok(()),
        };
        if !escaped
            && matches!(d, Datum::List(..))
            && xs.first().is_some_and(|d| self.is_ellipsis(d))
        {
            if xs.len() != 2 || tail.is_some() {
                return Err(syntax("Ellipsis escape requires one template"));
            }
            return self.validate(c, &xs[1], dimensions, depth, true, nesting + 1);
        }
        let mut i = 0;
        while i < xs.len() {
            let repeats = c.template_repetitions(&xs[i + 1..], escaped, |d| self.is_ellipsis(d))?;
            self.validate(c, &xs[i], dimensions, depth + repeats, escaped, nesting + 1)?;
            if repeats > 0 {
                let mut vars = Vec::new();
                self.template_variables(
                    c,
                    &xs[i],
                    dimensions,
                    depth + repeats,
                    escaped,
                    &mut vars,
                )?;
                for axis in depth..depth + repeats {
                    if !vars.iter().any(|(_, axes)| axes.contains(&axis)) {
                        return Err(syntax(
                            "Template repetition has no variable with enough dimensions",
                        ));
                    }
                }
            }
            i += 1 + repeats;
        }
        if let Some(tail) = tail {
            self.validate(c, tail, dimensions, depth, escaped, nesting + 1)?;
        }
        Ok(())
    }
    pub(super) fn expand(&self, c: &mut Compiler<'_>, datum: &Datum) -> Result<Datum> {
        if let Some((slot, variable)) = &self.procedure {
            return c.apply_transformer(slot, *variable, datum);
        }
        if let Some((names, runtime)) = &self.enumeration {
            if datum.as_symbol().is_some() {
                return Err(Error::try_message(
                    ErrorKind::Compile,
                    "Enumeration syntax requires application",
                ));
            }
            let xs = datum
                .proper()
                .map_err(|_| syntax("Enumeration syntax requires application"))?;
            if runtime.is_none() && xs.len() != 2 {
                return Err(syntax("Enumeration name requires one member"));
            }
            let mut members = Vec::new();
            for d in &xs[1..] {
                let name = if let Datum::Identifier(id) = d {
                    id.name.as_str()
                } else {
                    d.as_symbol()
                        .ok_or_else(|| syntax("Expected enumeration member name"))?
                };
                let mut known = false;
                for member in names {
                    let compared = if member.len() == name.len() {
                        name.len()
                    } else {
                        0
                    };
                    copy_work::charge(c, 0, 1 + compared as u64)?;
                    if member == name {
                        known = true;
                        break;
                    }
                }
                if !known {
                    let mut error = syntax("Unknown enumeration member");
                    if let Some(span) = d.source() {
                        error.set_diagnostic_span(span.clone());
                    }
                    return Err(error);
                }
                copy_work::text(c, name)?;
                copy_work::reserve_slots(c, &mut members, 1)?;
                members.push(crate::Datum::Symbol(crate::syntax::identifier_text(name)?));
            }
            return if let Some(slot) = runtime {
                copy_work::text(c, slot)?;
                copy_work::text(c, slot)?;
                copy_work::charge(c, core::mem::size_of::<Identifier>() as u64, 1)?;
                let mut call = Vec::new();
                copy_work::reserve_slots(c, &mut call, 3)?;
                call.push(Datum::Builtin("%enum-create"));
                call.push(Datum::Identifier(crate::syntax::syntax_box(Identifier {
                    name: crate::syntax::identifier_text(slot)?,
                    key: c.fresh_syntax_key()?,
                    binding: IdentifierBinding::Runtime(crate::syntax::identifier_text(slot)?),
                    reference: None,
                    definition: None,
                    source: None,
                })?));
                call.push(Datum::Constant(crate::Datum::list(members)));
                Ok(Datum::list(call))
            } else {
                Ok(Datum::Constant(members.remove(0)))
            };
        }
        if let Some(getter) = &self.getter {
            if let Datum::List(xs, tail, _) = datum {
                if xs.first().and_then(|d| c.keyword(d)).as_deref() == Some("set!") {
                    let setter = self.setter.as_ref().ok_or_else(|| {
                        super::error("Identifier macro does not support assignment")
                    })?;
                    return self
                        .apply(c, setter, datum)?
                        .ok_or_else(|| syntax("Identifier assignment pattern did not match"));
                }
                let operator = self
                    .apply(c, getter, &xs[0])?
                    .ok_or_else(|| syntax("Identifier getter did not match"))?;
                copy_work::forms(c, &xs[1..], tail.as_deref())?;
                let mut out = Vec::new();
                copy_work::reserve_slots(c, &mut out, xs.len())?;
                out.push(operator);
                Datum::extend_copies(&mut out, &xs[1..], &c.expansion.cancellation)?;
                let tail = tail
                    .as_deref()
                    .map(|datum| {
                        crate::syntax::syntax_box(datum.try_copy(&c.expansion.cancellation)?)
                    })
                    .transpose()?;
                return Ok(Datum::List(out, tail, datum.source().cloned()));
            }
            return self
                .apply(c, getter, datum)?
                .ok_or_else(|| syntax("Identifier getter did not match"));
        }
        if !matches!(datum, Datum::List(..)) {
            return Err(super::error("Pattern macro requires an application"));
        }
        if let Datum::List(xs, _, _) = datum {
            if xs.first().and_then(|d| c.keyword(d)).as_deref() == Some("set!") {
                return Err(super::error("Pattern macro does not support assignment"));
            }
        }
        for rule in &self.rules {
            if let Some(result) = self.apply(c, rule, datum)? {
                return Ok(result);
            }
        }
        Err(syntax("No syntax-rules pattern matched"))
    }
    fn apply(&self, c: &mut Compiler<'_>, rule: &Rule, datum: &Datum) -> Result<Option<Datum>> {
        let mut captures = Captures::new();
        if matches(c, &rule.pattern, datum, &mut captures)? {
            Ok(Some(self.render(
                c,
                &rule.template,
                false,
                0,
                &mut TemplateState {
                    rule,
                    captures: &captures,
                    path: Vec::new(),
                    introduced: BTreeMap::new(),
                },
            )?))
        } else {
            Ok(None)
        }
    }
    pub(super) fn enumeration(names: Vec<String>, runtime: Option<String>) -> Result<Self> {
        if crate::runtime_costs::consume_enumeration_context_arc_failure() {
            return Err(Error::allocation_failed(
                "Enumeration definition context allocation failed",
            ));
        }
        Ok(Self {
            source: None,
            rules: Vec::new(),
            getter: None,
            setter: None,
            enumeration: Some((names, runtime)),
            definitions: BTreeMap::new(),
            definition_references: BTreeMap::new(),
            definition_context: crate::syntax::share(crate::syntax::Context::default())?,
            ellipsis: Vec::new(),
            procedure: None,
        })
    }
    pub(super) fn procedural(
        c: &Compiler<'_>,
        source: &Datum,
        slot: String,
        variable: bool,
    ) -> Result<Self> {
        let mut definitions = BTreeMap::new();
        let mut ellipsis = Vec::new();
        collect_identifiers(c, source, &mut definitions, &mut ellipsis)?;
        Ok(Self {
            source: c.datum_location(source),
            rules: Vec::new(),
            getter: None,
            setter: None,
            enumeration: None,
            definitions,
            definition_references: template_references(c, core::slice::from_ref(source))?,
            definition_context: crate::syntax::share(c.syntax_context_for(source)?)?,
            ellipsis,
            procedure: Some((slot, variable)),
        })
    }
    fn render(
        &self,
        c: &mut Compiler<'_>,
        d: &Datum,
        escaped: bool,
        nesting: usize,
        state: &mut TemplateState<'_>,
    ) -> Result<Datum> {
        c.expansion_tick()?;
        if nesting > c.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Expanded syntax nesting limit exceeded",
            ));
        }
        if let Some(name) = d.as_symbol() {
            if let Some(capture) = state.captures.get(name) {
                if let Capture::One(input) = capture {
                    return input.copy(c);
                }
                let rank = state
                    .rule
                    .dimensions
                    .get(name)
                    .ok_or_else(|| syntax("Missing pattern variable dimensions"))?;
                let start = state
                    .path
                    .len()
                    .checked_sub(*rank)
                    .ok_or_else(|| syntax("Pattern variable used outside repetition"))?;
                return match navigate(capture, &state.path[start..])? {
                    Capture::One(input) => input.copy(c),
                    Capture::Many(_) => Err(syntax("Pattern variable used outside repetition")),
                };
            }
            let original = if let Datum::Identifier(id) = d {
                id.name.as_str()
            } else {
                name
            };
            let binding = self
                .definitions
                .get(name)
                .ok_or_else(|| syntax("Missing template identifier context"))?;
            let definition = self.definition_references.get(name);
            copy_work::binding(c, binding)?;
            if let Some(reference) = definition {
                copy_work::definition(c, reference)?;
            }
            copy_work::text(c, original)?;
            copy_work::charge(c, core::mem::size_of::<Identifier>() as u64, 1)?;
            let key = if let Some(key) = state.introduced.get(name) {
                copy_work::text(c, key)?;
                let changed = c.introductions[key].0 != original;
                if changed {
                    copy_work::text(c, original)?;
                    c.introductions.get_mut(key).unwrap().0 =
                        crate::syntax::identifier_text(original)?;
                }
                crate::syntax::identifier_text(key)?
            } else {
                copy_work::entry(c, name)?;
                copy_work::text(c, original)?;
                // 上界包括身份表、分组表及输出所持的生成名。碰撞每次单独收费。
                copy_work::charge(c, 2 * 96 + 5 * GENERATED_KEY_BYTES, 5 * GENERATED_KEY_BYTES)?;
                let key = c.fresh_syntax_key()?;
                // 同次规则应用的所有引入项共享首个标识符的分组。
                let group = match state.introduced.first_key_value() {
                    Some((_, first)) => c.introductions[first].1.clone(),
                    None => key.clone(),
                };
                c.introductions.insert_owned(
                    Compiler::copy_mark_text(&key)?,
                    (
                        Compiler::copy_mark_text(original)?,
                        Compiler::copy_mark_text(&group)?,
                    ),
                )?;
                c.introduction_contexts
                    .entry(group)
                    .or_insert_with(|| self.definition_context.clone());
                state.introduced.insert(
                    crate::syntax::identifier_text(name)?,
                    crate::syntax::identifier_text(&key)?,
                );
                key
            };
            return Ok(Datum::Identifier(crate::syntax::syntax_box(Identifier {
                name: crate::syntax::identifier_text(original)?,
                key,
                binding: crate::syntax::copy_binding(binding.map_name(String::as_str))?,
                reference: None,
                definition: definition
                    .map(|r| crate::syntax::copy_definition((&r.key, &r.regions)))
                    .transpose()?,
                source: d.source().cloned(),
            })?));
        }
        let (xs, tail, vector) = match d {
            Datum::List(xs, tail, _) => (xs.as_slice(), tail.as_deref(), false),
            Datum::Vector(xs, _) => (xs.as_slice(), None, true),
            _ => {
                copy_work::datum(c, d)?;
                return d.try_copy(&c.expansion.cancellation);
            }
        };
        if !escaped && !vector && xs.first().is_some_and(|d| self.is_ellipsis(d)) {
            return self.render(c, &xs[1], true, nesting + 1, state);
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < xs.len() {
            let repeats = c.template_repetitions(&xs[i + 1..], escaped, |d| self.is_ellipsis(d))?;
            if repeats == 0 {
                copy_work::reserve_slots(c, &mut out, 1)?;
                out.push(self.render(c, &xs[i], escaped, nesting + 1, state)?);
            } else {
                self.repeat(c, &xs[i], repeats, nesting + 1, &mut out, state)?;
            }
            i += 1 + repeats;
        }
        if vector {
            return Ok(Datum::Vector(out, d.source().cloned()));
        }
        let tail = tail
            .map(|d| self.render(c, d, escaped, nesting + 1, state))
            .transpose()?;
        if out.is_empty() {
            if let Some(tail) = tail {
                return Ok(tail);
            }
        }
        if let Some(Datum::List(more, rest, _)) = tail {
            copy_work::reserve_slots(c, &mut out, more.len())?;
            out.extend(more);
            Ok(Datum::List(out, rest, d.source().cloned()))
        } else {
            if tail.is_some() {
                copy_work::charge(c, core::mem::size_of::<Datum>() as u64, 1)?;
            }
            let tail = tail
                .map(|tail| {
                    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(tail).map_err(|_| {
                        Error::allocation_failed("Cannot allocate syntax template tail")
                    })
                })
                .transpose()?;
            Ok(Datum::List(out, tail, d.source().cloned()))
        }
    }
    fn repeat(
        &self,
        c: &mut Compiler<'_>,
        d: &Datum,
        count: usize,
        nesting: usize,
        out: &mut Vec<Datum>,
        state: &mut TemplateState<'_>,
    ) -> Result<()> {
        if count == 0 {
            copy_work::reserve_slots(c, out, 1)?;
            out.push(self.render(c, d, false, nesting + 1, state)?);
            return Ok(());
        }
        let mut names = Vec::new();
        self.template_variables(
            c,
            d,
            &state.rule.dimensions,
            state.path.len() + count,
            false,
            &mut names,
        )?;
        let mut length = None;
        for (name, axes) in names {
            if !axes.contains(&state.path.len()) {
                continue;
            }
            let Capture::Many(items) = navigate(&state.captures[name], &state.path[axes.start..])?
            else {
                return Err(syntax("Invalid repetition dimensions"));
            };
            if length.is_some_and(|length| length != items.len()) {
                return Err(syntax("Repetition dimensions have different lengths"));
            }
            length = Some(items.len());
        }
        let length = length.ok_or_else(|| syntax("Repetition has no driving pattern variable"))?;
        for index in 0..length {
            copy_work::reserve_slots(c, &mut state.path, 1)?;
            state.path.push(index);
            let result = self.repeat(c, d, count - 1, nesting + 1, out, state);
            state.path.pop();
            result?;
        }
        Ok(())
    }
}
fn navigate<'a, 'input>(
    capture: &'a Capture<'input>,
    path: &[usize],
) -> Result<&'a Capture<'input>> {
    let mut capture = capture;
    for &index in path {
        if let Capture::Many(items) = capture {
            capture = items
                .get(index)
                .ok_or_else(|| syntax("Repetition index outside dimensions"))?;
        } else {
            break;
        }
    }
    Ok(capture)
}
impl Transformer {
    fn template_variables<'a>(
        &self,
        c: &Compiler<'_>,
        d: &'a Datum,
        dimensions: &BTreeMap<String, usize>,
        level: usize,
        escaped: bool,
        out: &mut Vec<(&'a str, core::ops::Range<usize>)>,
    ) -> Result<()> {
        copy_work::charge(c, 0, 1)?;
        if let Some(name) = d.as_symbol() {
            if let Some(rank) = dimensions.get(name) {
                let start = level
                    .checked_sub(*rank)
                    .ok_or_else(|| syntax("Pattern variable requires more ellipses"))?;
                copy_work::reserve_slots(c, out, 1)?;
                out.push((name, start..level));
            }
            return Ok(());
        }
        let (items, tail) = match d {
            Datum::List(items, tail, _) => (items, tail.as_deref()),
            Datum::Vector(items, _) => (items, None),
            _ => return Ok(()),
        };
        if !escaped
            && matches!(d, Datum::List(..))
            && items.first().is_some_and(|x| self.is_ellipsis(x))
        {
            // validate checks the escape's arity before collecting its variables.
            return self.template_variables(c, &items[1], dimensions, level, true, out);
        }
        let mut i = 0;
        while i < items.len() {
            let repeats =
                c.template_repetitions(&items[i + 1..], escaped, |d| self.is_ellipsis(d))?;
            self.template_variables(c, &items[i], dimensions, level + repeats, escaped, out)?;
            i += 1 + repeats;
        }
        if let Some(tail) = tail {
            self.template_variables(c, tail, dimensions, level, escaped, out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "capture_workspace_tests.rs"]
mod capture_workspace_tests;

#[cfg(test)]
mod export_walk_tests {
    use super::*;
    use crate::compiler::{Expansion, MacroSlots, Realm};

    fn graph(count: usize) -> MacroSlots {
        let mut slots = MacroSlots::default();
        let nodes = slots.prepare_write(count, &Expansion::default()).unwrap();
        for id in 0..count {
            let mut transformer = Transformer::enumeration(Vec::new(), None).unwrap();
            transformer
                .definitions
                .insert("child".into(), IdentifierBinding::Macro((id + 1) % count));
            if id == 0 || id + 1 == count {
                transformer.definitions.insert(
                    "local".into(),
                    IdentifierBinding::Runtime(alloc::format!("local-{id}")),
                );
            }
            nodes.push(Some(transformer.into_shared().unwrap()));
        }
        slots
    }

    #[test]
    fn deep_cycle_freezes_root_and_leaf_without_call_stack_growth() {
        let slots = graph(4096);
        let mut realm = Realm::default();
        slots
            .freeze_runtime_bindings(0, &mut realm, &Expansion::default())
            .unwrap();
        assert!(realm.is_frozen("local-0"));
        assert!(realm.is_frozen("local-4095"));
        assert!(!realm.is_frozen("local-1"));
    }

    #[test]
    fn cancelled_and_budget_limited_walks_can_retry() {
        let mut slots = graph(3);
        let mut realm = Realm::default();
        let mut expansion = Expansion::default();
        expansion.cancellation.cancel();
        assert_eq!(
            slots
                .freeze_runtime_bindings(0, &mut realm, &expansion)
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        expansion.cancellation.reset_owned();
        expansion.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: 1,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
        assert_eq!(
            slots
                .freeze_runtime_bindings(0, &mut realm, &expansion)
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        assert!(!realm.is_frozen("local-2"));
        expansion.attach_budget(None);
        slots
            .freeze_runtime_bindings(0, &mut realm, &expansion)
            .unwrap();
        assert!(realm.is_frozen("local-0"));
        assert!(realm.is_frozen("local-2"));

        slots.prepare_write(0, &expansion).unwrap()[1] = None;
        let failure = slots
            .freeze_runtime_bindings(0, &mut realm, &expansion)
            .unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Library);
        assert_eq!(failure.message.as_str(), "Uninitialized exported macro");
    }
}
