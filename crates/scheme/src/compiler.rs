use crate::env_bindings::{Node, OrderedBindings};
use crate::{Datum as RuntimeDatum, Error, ErrorKind, Limits, Result};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec,
    vec::Vec,
};
use triomphe::Arc;
mod bindings;
mod expansion;
mod input_syntax;
#[cfg(test)]
mod interaction_snapshot_tests;
mod realm_bindings;
use realm_bindings::ScopeBindings;
#[cfg(feature = "test-support")]
pub(crate) mod record_allocation_probe;
mod record_scope;
mod shared_names;
use record_scope::RecordScope;
use shared_names::SharedNames;
mod syntax_case;
pub(crate) use expansion::Expansion;
mod code_install;
pub(crate) mod syntax_rules;
#[cfg(test)]
mod tests;
mod user_libraries;
mod verifier;

#[derive(Clone)]
pub(crate) struct Realm {
    pub(crate) library_set: crate::LibrarySet,
    libraries: triomphe::Arc<Vec<user_libraries::Library>>,
    declaration_count: usize,
    // Number of registered source forms already included in this interaction snapshot.
    registered_source_forms: usize,
    macros: MacroSlots,
    records: Arc<RecordBindings>,
    frozen: Option<triomphe::Arc<OrderedBindings<String, ()>>>,
    interaction: Option<triomphe::Arc<InteractionBindings>>,
    binding_regions: realm_bindings::BindingRegions,
}

impl Default for Realm {
    fn default() -> Self {
        Self::try_default().expect("compiler realm allocation failed; use Realm::try_default")
    }
}

impl Realm {
    pub(crate) fn try_default() -> Result<Self> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_realm_arc_failure() {
            return Err(Error::allocation_failed("Compiler realm allocation failed"));
        }
        let libraries = triomphe::Arc::try_new(Vec::new())
            .map_err(|_| Error::allocation_failed("Compiler realm library allocation failed"))?;
        let records = Arc::try_new(RecordBindings::default())
            .map_err(|_| Error::allocation_failed("Compiler realm record allocation failed"))?;
        Ok(Self {
            library_set: crate::LibrarySet::default(),
            libraries,
            declaration_count: 0,
            registered_source_forms: 0,
            macros: MacroSlots::default(),
            records,
            frozen: None,
            interaction: None,
            binding_regions: realm_bindings::BindingRegions::default(),
        })
    }
}

type RecordBindings = OrderedBindings<String, (String, String)>;

type MacroSlot = Option<triomphe::Arc<syntax_rules::Transformer>>;

#[derive(Clone, Default)]
struct MacroSlots(Option<triomphe::Arc<Vec<MacroSlot>>>);

impl core::ops::Deref for MacroSlots {
    type Target = [MacroSlot];

    fn deref(&self) -> &[MacroSlot] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}

impl MacroSlots {
    fn prepare_write(
        &mut self,
        additional: usize,
        expansion: &Expansion,
    ) -> Result<&mut Vec<MacroSlot>> {
        expansion.cancellation.check()?;
        let len = self.len();
        let required = len
            .checked_add(additional)
            .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Macro slot count overflow"))?;
        let private = self.0.as_mut().and_then(triomphe::Arc::get_mut);
        let shared = private.is_none();
        let capacity = if shared {
            required
        } else if private.as_ref().is_some_and(|v| v.capacity() < required) {
            required.max(len.saturating_mul(2)).max(4)
        } else {
            0
        };
        let header = if shared {
            core::mem::size_of::<Vec<MacroSlot>>() + 2 * core::mem::size_of::<usize>()
        } else {
            0
        };
        if let Some(budget) = &expansion.budget {
            let bytes = capacity
                .saturating_mul(core::mem::size_of::<MacroSlot>())
                .saturating_add(header);
            let copied = if shared || capacity != 0 { len } else { 0 };
            budget.reserve(bytes as u64, 0, 0, (copied as u64).saturating_add(1))?;
        }
        let reserve_error = |_| Error::allocation_failed("Cannot reserve macro slots");
        if let Some(slots) = private {
            if capacity != 0 {
                slots
                    .try_reserve_exact(capacity - len)
                    .map_err(reserve_error)?;
            }
        } else {
            let mut slots = Vec::new();
            slots.try_reserve_exact(capacity).map_err(reserve_error)?;
            for chunk in self.chunks(64) {
                expansion.cancellation.check()?;
                slots.extend_from_slice(chunk);
            }
            expansion.cancellation.check()?;
            self.0 = Some(
                triomphe::Arc::try_new(slots)
                    .map_err(|_| Error::allocation_failed("Cannot share macro slots"))?,
            );
        }
        Ok(self
            .0
            .as_mut()
            .and_then(triomphe::Arc::get_mut)
            .expect("private macro slots"))
    }
}

#[derive(Clone, Default)]
struct InteractionBindings {
    next_generated_identifier: usize,
    imports: crate::libraries::SharedImports,
    globals: SharedNames<()>,
    syntax: SyntaxScope,
    records: RecordScope,
}
impl Expansion {
    fn reserve_binding_entry(&self, payload: u64, header: usize) -> Result<()> {
        self.cancellation.check()?;
        if let Some(budget) = &self.budget {
            budget.reserve(
                payload.saturating_add(header as u64),
                0,
                0,
                payload.saturating_add(1),
            )?;
        }
        Ok(())
    }
    fn reserve_frame<T>(&self, frames: &mut Vec<T>) -> Result<()> {
        self.reserve_binding_entry(0, core::mem::size_of::<T>())?;
        frames
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot grow compiler scope stack"))
    }
    fn reserve_import_copy(&self, imports: &crate::libraries::Imports) -> Result<()> {
        self.cancellation.check()?;
        if self.budget.is_some() {
            for (name, binding) in imports.iter() {
                let text = (name.len() as u64).saturating_add(binding.canonical.len() as u64);
                self.reserve_binding_entry(
                    text,
                    core::mem::size_of::<(String, crate::libraries::Binding)>(),
                )?;
                for phase in binding.phases.as_slice() {
                    self.reserve_binding_entry(
                        phase.bits().div_ceil(8),
                        core::mem::size_of_val(phase),
                    )?;
                }
            }
        }
        self.cancellation.check()
    }
    fn copy_imports(
        &self,
        imports: &crate::libraries::Imports,
    ) -> Result<crate::libraries::Imports> {
        self.reserve_import_copy(imports)?;
        imports.try_copy(&self.cancellation)
    }
}
impl InteractionBindings {
    fn mutable_imports<'a>(
        imports: &'a mut crate::libraries::SharedImports,
        expansion: &Expansion,
    ) -> Result<&'a mut crate::libraries::Imports> {
        expansion.cancellation.check()?;
        if !imports.is_unique() {
            *imports = crate::libraries::share_imports(expansion.copy_imports(imports)?)?;
        }
        Ok(triomphe::Arc::get_mut(imports).expect("private import table"))
    }
    fn publish(self, expansion: &Expansion) -> Result<triomphe::Arc<Self>> {
        expansion.cancellation.check()?;
        if let Some(budget) = &expansion.budget {
            budget.reserve(
                (core::mem::size_of::<Self>() + 2 * core::mem::size_of::<usize>()) as u64,
                0,
                0,
                1,
            )?;
        }
        triomphe::Arc::try_new(self)
            .map_err(|_| Error::allocation_failed("Cannot publish interaction bindings"))
    }

    fn resume(snapshot: triomphe::Arc<Self>, expansion: &Expansion) -> Result<Self> {
        expansion.cancellation.check()?;
        let shared = match triomphe::Arc::try_unwrap(snapshot) {
            Ok(owned) => return Ok(owned),
            Err(shared) => shared,
        };
        if expansion.budget.is_some() {
            // 保留交互提交的资源预算。底层名称表在首次写入时复制。
            let entry = |bytes, storage| expansion.reserve_binding_entry(bytes, storage);
            for name in shared.globals.keys() {
                entry(name.len() as u64, core::mem::size_of::<String>())?;
            }
            for name in shared.syntax.bindings.keys() {
                entry(name.len() as u64, core::mem::size_of::<(String, usize)>())?;
            }
            for (name, (rtd, rcd)) in shared.records.iter() {
                entry(
                    (name.len() as u64)
                        .saturating_add(rtd.len() as u64)
                        .saturating_add(rcd.len() as u64),
                    core::mem::size_of::<(String, String, String)>(),
                )?;
            }
        }
        expansion.cancellation.check()?;
        Ok((*shared).clone())
    }
}
impl Realm {
    pub(crate) fn interaction_import(&self, name: &str) -> Option<&crate::libraries::Binding> {
        self.interaction.as_ref()?.imports.get(name)
    }
    pub(crate) fn interaction_imports(
        &self,
    ) -> impl Iterator<Item = (&String, &crate::libraries::Binding)> {
        self.interaction.iter().flat_map(|s| s.imports.iter())
    }
    pub(crate) fn try_syntax_bindings(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        if let Some(state) = &self.interaction {
            names
                .try_reserve_exact(state.syntax.bindings.len())
                .map_err(|_| Error::allocation_failed("Cannot allocate syntax binding names"))?;
            for name in state.syntax.bindings.keys() {
                names.push(crate::syntax::identifier_text(name)?);
            }
        }
        Ok(names)
    }
}

// 内部核心绑定有独立类型，源代码中的任何转义标识符都不能伪造它。
#[derive(Debug)]
pub(crate) enum Datum {
    Unspecified,
    Boolean(bool, Option<crate::SourceSpan>),
    Symbol(String, Option<crate::SourceSpan>),
    Identifier(Box<Identifier>),
    Core(&'static str),
    Builtin(&'static str),
    Constant(RuntimeDatum),
    RecordSetup(triomphe::Arc<RecordSetup>),
    List(Vec<Datum>, Option<Box<Datum>>, Option<crate::SourceSpan>),
    Vector(Vec<Datum>, Option<crate::SourceSpan>),
    Literal(RuntimeDatum, Option<crate::SourceSpan>),
    Embedded(crate::heap::Value),
    SyntaxPlan(triomphe::Arc<crate::syntax::Plan>),
    PatternBody(triomphe::Arc<syntax_case::Body>),
}
// 生产编译路径必须使用可失败复制，禁止隐式容器克隆重新引入终止式分配。
#[cfg(test)]
impl Clone for Datum {
    fn clone(&self) -> Self {
        // 合成语法仍包含未编译的源码子树；复制它们不能叠加宿主调用栈。
        let mut pending = vec![(self, false)];
        let mut copied = Vec::new();
        while let Some((datum, complete)) = pending.pop() {
            match datum {
                Self::List(items, tail, source) => {
                    if complete {
                        let tail = tail.as_ref().map(|_| Box::new(copied.pop().unwrap()));
                        let items = copied.split_off(copied.len() - items.len());
                        copied.push(Self::List(items, tail, source.clone()));
                    } else {
                        pending.push((datum, true));
                        if let Some(tail) = tail {
                            pending.push((tail, false));
                        }
                        pending.extend(items.iter().rev().map(|item| (item, false)));
                    }
                }
                Self::Vector(items, source) => {
                    if complete {
                        let items = copied.split_off(copied.len() - items.len());
                        copied.push(Self::Vector(items, source.clone()));
                    } else {
                        pending.push((datum, true));
                        pending.extend(items.iter().rev().map(|item| (item, false)));
                    }
                }
                Self::Unspecified => copied.push(Self::Unspecified),
                Self::Boolean(value, source) => copied.push(Self::Boolean(*value, source.clone())),
                Self::Symbol(name, source) => {
                    copied.push(Self::Symbol(name.clone(), source.clone()))
                }
                Self::Identifier(value) => copied.push(Self::Identifier(value.clone())),
                Self::Core(value) => copied.push(Self::Core(value)),
                Self::Builtin(value) => copied.push(Self::Builtin(value)),
                Self::Constant(value) => copied.push(Self::Constant(value.clone())),
                Self::RecordSetup(value) => copied.push(Self::RecordSetup(value.clone())),
                Self::Literal(value, source) => {
                    copied.push(Self::Literal(value.clone(), source.clone()))
                }
                Self::Embedded(value) => copied.push(Self::Embedded(value.clone())),
                Self::SyntaxPlan(value) => copied.push(Self::SyntaxPlan(value.clone())),
                Self::PatternBody(value) => copied.push(Self::PatternBody(value.clone())),
            }
        }
        copied.pop().unwrap()
    }
}
pub(crate) type IdentifierBinding = ResolvedBinding<String>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedBinding<T> {
    Runtime(T),
    Standard(T),
    Syntax(T),
    Macro(usize),
    Unbound(T),
}
impl<T> ResolvedBinding<T> {
    pub(crate) fn map_name<'a, U>(
        &'a self,
        convert: impl FnOnce(&'a T) -> U,
    ) -> ResolvedBinding<U> {
        match self {
            Self::Runtime(s) => ResolvedBinding::Runtime(convert(s)),
            Self::Standard(s) => ResolvedBinding::Standard(convert(s)),
            Self::Syntax(s) => ResolvedBinding::Syntax(convert(s)),
            Self::Unbound(s) => ResolvedBinding::Unbound(convert(s)),
            Self::Macro(id) => ResolvedBinding::Macro(*id),
        }
    }
}
impl crate::libraries::Binding {
    pub(crate) fn resolved(&self) -> ResolvedBinding<&str> {
        if let Some(id) = self.canonical.strip_prefix("\0macro:") {
            ResolvedBinding::Macro(id.parse().expect("internal macro index"))
        } else if self.syntax {
            ResolvedBinding::Syntax(&self.canonical)
        } else if self.canonical.starts_with('\0') {
            ResolvedBinding::Runtime(&self.canonical)
        } else {
            ResolvedBinding::Standard(&self.canonical)
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Identifier {
    pub source: Option<crate::SourceSpan>,
    pub name: String,
    pub key: String,
    pub binding: IdentifierBinding,
    pub reference: Option<triomphe::Arc<ReferenceBoundary>>,
    pub definition: Option<DefinitionReference>,
}
#[derive(Clone, Debug)]
pub(crate) struct DefinitionReference {
    pub key: String,
    pub regions: Vec<usize>,
}
impl Realm {
    pub(crate) fn identifier_regions<'a>(
        &'a self,
        id: &'a Identifier,
    ) -> impl Iterator<Item = (&'a str, Option<&'a realm_bindings::BindingRegion>)> {
        id.definition.iter().flat_map(move |reference| {
            reference.regions.iter().map(move |index| {
                (
                    reference.key.as_str(),
                    self.binding_regions.get(*index).map(|region| &**region),
                )
            })
        })
    }
    pub(crate) fn resolve_identifier_ref<'a>(
        &'a self,
        id: &'a Identifier,
    ) -> &'a IdentifierBinding {
        self.identifier_regions(id)
            .find_map(|(key, region)| region?.get(key))
            .unwrap_or(&id.binding)
    }
}
#[derive(Clone, Debug)]
pub(crate) struct ReferenceBoundary {
    runtime: BTreeSet<String>,
    macros: BTreeSet<usize>,
    records: BTreeSet<(String, String)>,
    pub context: triomphe::Arc<crate::syntax::Context>,
}
impl Datum {
    // 用显式栈复制子树，避免深列表占用宿主调用栈。
    pub(crate) fn try_copy(&self, cancellation: &crate::Cancellation) -> Result<Datum> {
        if !matches!(self, Self::List(..) | Self::Vector(..)) {
            cancellation.check()?;
            return self.copy_atom(cancellation);
        }
        let storage = |_| Error::allocation_failed("Cannot copy syntax data");
        let mut pending = Vec::new();
        let mut output = Vec::new();
        pending.try_reserve(1).map_err(storage)?;
        pending.push((self, false));
        while let Some((node, finish)) = pending.pop() {
            cancellation.check()?;
            let sequence = match node {
                Datum::List(items, tail, _) => Some((items.as_slice(), tail.as_deref())),
                Datum::Vector(items, _) => Some((items.as_slice(), None)),
                _ => None,
            };
            let value = if let Some((items, tail)) = sequence {
                if !finish {
                    pending
                        .try_reserve(items.len().saturating_add(2))
                        .map_err(storage)?;
                    pending.push((node, true));
                    if let Some(tail) = tail {
                        pending.push((tail, false));
                    }
                    pending.extend(items.iter().rev().map(|child| (child, false)));
                    continue;
                }
                let tail = tail
                    .map(|_| crate::syntax::syntax_box(output.pop().expect("dotted tail")))
                    .transpose()?;
                let mut children = Vec::new();
                children.try_reserve_exact(items.len()).map_err(storage)?;
                children.extend(output.drain(output.len() - items.len()..));
                if matches!(node, Datum::Vector(_, _)) {
                    Datum::Vector(children, node.source().cloned())
                } else {
                    Datum::List(children, tail, node.source().cloned())
                }
            } else {
                node.copy_atom(cancellation)?
            };
            output.try_reserve(1).map_err(storage)?;
            output.push(value);
        }
        Ok(output.pop().expect("syntax root"))
    }

    fn copy_atom(&self, cancellation: &crate::Cancellation) -> Result<Self> {
        Ok(match self {
            Datum::Symbol(name, span) => {
                Datum::Symbol(crate::syntax::identifier_text(name)?, span.clone())
            }
            Datum::Identifier(id) => {
                Datum::Identifier(crate::syntax::copy_output_identifier(id, &id.key)?)
            }
            Datum::Literal(value, span) => {
                Datum::Literal(value.copy_for_location(Some(cancellation))?, span.clone())
            }
            Datum::Constant(value) => Datum::Constant(value.copy_for_location(Some(cancellation))?),
            Datum::Boolean(value, span) => Datum::Boolean(*value, span.clone()),
            Datum::Unspecified => Datum::Unspecified,
            Datum::Core(name) => Datum::Core(name),
            Datum::Builtin(name) => Datum::Builtin(name),
            Datum::Embedded(value) => Datum::Embedded(value.clone()),
            Datum::PatternBody(body) => Datum::PatternBody(body.clone()),
            Datum::RecordSetup(setup) => Datum::RecordSetup(setup.clone()),
            Datum::SyntaxPlan(plan) => Datum::SyntaxPlan(plan.clone()),
            Datum::List(..) | Datum::Vector(..) => unreachable!(),
        })
    }

    pub(crate) fn copy_list_tail(
        items: &[Self],
        tail: Option<&Self>,
        cancellation: &crate::Cancellation,
    ) -> Result<Self> {
        let children = Self::copy_items(items, cancellation)?;
        let tail = tail
            .map(|d| crate::syntax::syntax_box(d.try_copy(cancellation)?))
            .transpose()?;
        Ok(Self::List(children, tail, None))
    }

    fn copy_items(items: &[Self], cancellation: &crate::Cancellation) -> Result<Vec<Self>> {
        let mut output = Vec::new();
        Self::extend_copies(&mut output, items, cancellation)?;
        Ok(output)
    }

    fn extend_copies(
        output: &mut Vec<Self>,
        items: &[Self],
        cancellation: &crate::Cancellation,
    ) -> Result<()> {
        cancellation.check()?;
        output
            .try_reserve_exact(items.len())
            .map_err(|_| Error::allocation_failed("Cannot copy syntax list"))?;
        for item in items {
            output.push(item.try_copy(cancellation)?);
        }
        Ok(())
    }

    pub(crate) fn trace_roots(
        &self,
        out: &mut impl crate::gc_work::TraceSink<crate::heap::Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> crate::Result<()> {
        syntax_rules::root_trace::datum(self, out, scan)
    }
    pub(crate) fn source(&self) -> Option<&crate::SourceSpan> {
        match self {
            Self::List(_, _, source)
            | Self::Vector(_, source)
            | Self::Symbol(_, source)
            | Self::Boolean(_, source)
            | Self::Literal(_, source) => source.as_ref(),
            Self::Identifier(id) => id.source.as_ref(),
            Self::RecordSetup(setup) => setup.source.as_ref(),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn from_runtime(d: &RuntimeDatum) -> Result<Self> {
        match d {
            RuntimeDatum::Unspecified => Ok(Self::Unspecified),
            RuntimeDatum::Boolean(b) => Ok(Self::Boolean(*b, None)),
            RuntimeDatum::Symbol(s) => Ok(Self::Symbol(s.clone(), None)),
            RuntimeDatum::Vector(xs) => Ok(Self::Vector(
                xs.iter()
                    .map(Self::from_runtime)
                    .collect::<Result<Vec<_>>>()?,
                None,
            )),
            RuntimeDatum::List(xs, tail) => {
                let mut xs = xs
                    .iter()
                    .map(Self::from_runtime)
                    .collect::<Result<Vec<_>>>()?;
                let mut tail = tail.as_deref().map(Self::from_runtime).transpose()?;
                while let Some(Self::List(more, next, _)) = tail {
                    xs.extend(more);
                    tail = next.map(|t| *t);
                }
                let tail = tail
                    .map(|value| {
                        <Box<_> as fallible_collections::FallibleBox<_>>::try_new(value).map_err(
                            |_| Error::allocation_failed("Cannot allocate compiler list tail"),
                        )
                    })
                    .transpose()?;
                Ok(Self::List(xs, tail, None))
            }
            _ => Ok(Self::Literal(d.clone(), None)),
        }
    }
    pub(crate) fn runtime(&self) -> Result<RuntimeDatum> {
        Ok(match self {
            Self::Unspecified => RuntimeDatum::Unspecified,
            Self::Boolean(b, _) => RuntimeDatum::Boolean(*b),
            Self::Symbol(s, _) => RuntimeDatum::Symbol(crate::syntax::identifier_text(s)?),
            Self::Identifier(id) => RuntimeDatum::Symbol(crate::syntax::identifier_text(&id.name)?),
            Self::Vector(xs, _) => RuntimeDatum::Vector(Self::runtime_items(xs)?),
            Self::Literal(d, _) | Self::Constant(d) => d.copy_for_location(None)?,
            Self::List(xs, tail, _) => {
                let values = Self::runtime_items(xs)?;
                let tail = tail
                    .as_deref()
                    .map(Self::runtime)
                    .transpose()?
                    .map(|value| {
                        <Box<_> as fallible_collections::FallibleBox<_>>::try_new(value).map_err(
                            |_| Error::allocation_failed("Cannot allocate runtime list tail"),
                        )
                    })
                    .transpose()?;
                RuntimeDatum::List(values, tail)
            }
            Self::Core(_)
            | Self::Builtin(_)
            | Self::RecordSetup(_)
            | Self::Embedded(_)
            | Self::SyntaxPlan(_)
            | Self::PatternBody(_) => {
                return Err(error("Internal syntax cannot be quoted"));
            }
        })
    }
    fn runtime_items(items: &[Self]) -> Result<Vec<RuntimeDatum>> {
        let mut values = Vec::new();
        values
            .try_reserve_exact(items.len())
            .map_err(|_| Error::allocation_failed("Cannot allocate runtime datum elements"))?;
        for item in items {
            values.push(item.runtime()?);
        }
        Ok(values)
    }
    fn symbol(n: &str) -> Self {
        Self::Symbol(n.into(), None)
    }
    fn list(xs: Vec<Self>) -> Self {
        Self::List(xs, None, None)
    }
    fn as_symbol(&self) -> Option<&str> {
        if let Self::Symbol(s, _) = self {
            Some(s)
        } else if let Self::Identifier(id) = self {
            Some(&id.key)
        } else {
            None
        }
    }
    fn syntax_error(&self, message: &str) -> Error {
        let mut failure = error(message);
        if let Some(source) = self.source() {
            failure.set_diagnostic_span(source.clone());
        }
        failure
    }
    fn proper(&self) -> Result<&[Self]> {
        if let Self::List(xs, None, _) = self {
            Ok(xs)
        } else {
            Err(self.syntax_error("Expected proper syntax list"))
        }
    }
}
#[derive(Debug)]
pub(crate) struct RecordSetup {
    source: Option<crate::SourceSpan>,
    name: String,
    rtd: String,
    rcd: String,
    type_expression: Datum,
    constructor_expression: Datum,
    initializer_records: Vec<RecordScope>,
}
#[derive(Clone, Default)]
struct SyntaxScope {
    runtime: Option<usize>,
    bindings: SharedNames<usize>,
    region: Option<usize>,
}
enum StagedForm {
    Input(usize),
    Expanded(Datum),
}

struct BodyExpansion {
    scope_depth: usize,
    forms: Vec<(StagedForm, Vec<SyntaxScope>)>,
    // 三类名字集合都在展开过程中增长。改用可分页的名称表后，
    // 每次插入都先预留，拒绝时返回资源错误并保留已登记的声明。
    declared: crate::name_table::NameTable<()>,
    definitions: crate::name_table::NameTable<()>,
    syntax_definitions: crate::name_table::NameTable<()>,
    expression: bool,
    local: bool,
}
struct ExpansionUses {
    runtime_depth: usize,
    macro_depth: usize,
    // 记录宏展开期间已经引用过的标识符。分页表让每次插入都走可失败路径，
    // 这样拒绝分配时不会中止宿主进程，已提交的引用保持原样。
    names: crate::name_table::NameTable<String>,
}

type ValueBindingGroup = (Vec<String>, Option<String>);

#[derive(Clone, Debug, Default)]
pub(crate) struct Instructions(Option<triomphe::Arc<Vec<Op>>>);

impl core::ops::Deref for Instructions {
    type Target = [Op];

    fn deref(&self) -> &[Op] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<Vec<Op>> for Instructions {
    fn from(code: Vec<Op>) -> Self {
        // This conversion is retained for internal fixtures and tests. Production
        // compilation uses `try_reserve_push`, which publishes through the
        // fallible triomphe constructor below.
        Self((!code.is_empty()).then(|| triomphe::Arc::new(code)))
    }
}

impl Instructions {
    pub(crate) fn into_unique_ops(self) -> Vec<Op> {
        self.0
            .and_then(triomphe::Arc::into_unique)
            .map(triomphe::UniqueArc::into_inner)
            .unwrap_or_default()
    }

    fn push_reserved(&mut self, op: Op) {
        triomphe::Arc::get_mut(self.0.as_mut().expect("reserved instruction storage"))
            .expect("private instruction storage after reservation")
            .push(op);
    }

    #[cfg(test)]
    pub(crate) fn as_mut_slice(&mut self) -> &mut [Op] {
        self.try_as_mut_slice(&crate::Cancellation::default())
            .expect("fixture instruction storage")
    }

    pub(crate) fn try_as_mut_slice(&mut self, cancellation: &crate::Cancellation) -> Result<&mut [Op]> {
        if self.0.is_none() {
            return Ok(&mut []);
        }
        self.try_reserve_push(0, cancellation)?;
        Ok(
            triomphe::Arc::get_mut(self.0.as_mut().expect("existing instruction storage"))
                .expect("private instructions after fallible copy")
                .as_mut_slice(),
        )
    }
    // 唯一一份指令存储按操作数增长时可能复制整段已共享的字节码；
    // 复制前先确认引用唯一，失败时原字节码保持共享且可分片回收。
    fn try_reserve_push(
        &mut self,
        additional: usize,
        cancellation: &crate::Cancellation,
    ) -> Result<()> {
        cancellation.check()?;
        match self.0.as_mut() {
            None => {
                let mut code = Vec::new();
                code.try_reserve_exact(additional)
                    .map_err(|_| Error::allocation_failed("Cannot allocate compiled bytecode"))?;
                self.0 =
                    Some(triomphe::Arc::try_new(code).map_err(|_| {
                        Error::allocation_failed("Cannot allocate compiled bytecode")
                    })?);
            }
            Some(code) => {
                if let Some(unique) = triomphe::Arc::get_mut(code) {
                    unique
                        .try_reserve(additional)
                        .map_err(|_| Error::allocation_failed("Cannot grow compiled bytecode"))?;
                } else {
                    let mut copy = Vec::new();
                    let count = code.len().checked_add(additional).ok_or_else(|| {
                        Error::allocation_failed("Shared bytecode capacity overflow")
                    })?;
                    copy.try_reserve_exact(count)
                        .map_err(|_| Error::allocation_failed("Cannot copy shared bytecode"))?;
                    for op in code.iter() {
                        copy.push(op.try_copy(cancellation)?);
                    }
                    self.0 =
                        Some(triomphe::Arc::try_new(copy).map_err(|_| {
                            Error::allocation_failed("Cannot copy shared bytecode")
                        })?);
                }
            }
        }
        Ok(())
    }
}

#[cfg(feature = "test-support")]
pub struct SharedInstructionProbe {
    original: Instructions,
    candidate: Instructions,
}

#[cfg(feature = "test-support")]
impl SharedInstructionProbe {
    pub fn try_new(value: RuntimeDatum) -> Result<Self> {
        let mut code = Vec::new();
        code.try_reserve_exact(2)
            .map_err(|_| Error::allocation_failed("Cannot allocate probe instructions"))?;
        code.push(Op::Constant(value));
        code.push(Op::Jump(1));
        let original =
            Instructions(Some(triomphe::Arc::try_new(code).map_err(|_| {
                Error::allocation_failed("Cannot share probe instructions")
            })?));
        Ok(Self {
            candidate: original.clone(),
            original,
        })
    }

    pub fn append(&mut self, cancellation: &crate::Cancellation) -> Result<()> {
        self.candidate.try_reserve_push(1, cancellation)?;
        self.candidate.push_reserved(Op::Return);
        Ok(())
    }

    pub fn patch(&mut self, cancellation: &crate::Cancellation) -> Result<()> {
        self.candidate.try_as_mut_slice(cancellation)?[1] = Op::Jump(0);
        Ok(())
    }

    pub fn shares_original(&self) -> bool {
        triomphe::Arc::ptr_eq(
            self.original.0.as_ref().unwrap(),
            self.candidate.0.as_ref().unwrap(),
        )
    }

    pub fn lengths(&self) -> (usize, usize) {
        (self.original.len(), self.candidate.len())
    }

    pub fn jump_targets(&self) -> (usize, usize) {
        let (Op::Jump(original), Op::Jump(candidate)) = (&self.original[1], &self.candidate[1])
        else {
            unreachable!()
        };
        (*original, *candidate)
    }

    pub fn values(&self) -> (&RuntimeDatum, &RuntimeDatum) {
        let (Op::Constant(original), Op::Constant(candidate)) =
            (&self.original[0], &self.candidate[0])
        else {
            unreachable!()
        };
        (original, candidate)
    }
}

#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(crate) enum Op {
    NativeHost(usize),
    Constant(RuntimeDatum),
    SyntaxPlan(Box<crate::syntax::Plan>),
    Builtin(&'static str),
    InvokeLibrary {
        library: usize,
        function: Option<usize>,
    },
    Load(String),
    LoadLocal(u16, u16),
    Standard(String),
    Declare(String),
    Define(String),
    Initialize(String),
    Set(String),
    SetLocal(u16, u16),
    Pop,
    Dup,
    Swap,
    CaseLambda(usize),
    CaseMatch(Vec<RuntimeDatum>),
    BindValues {
        function: usize,
        groups: triomphe::Arc<Vec<ValueBindingGroup>>,
        tail: bool,
    },
    Jump(usize),
    JumpFalse(usize),
    Closure(usize),
    Call(usize, bool),
    Return,
}

impl Op {
    /// Resolve the source binding name of a lexical `(depth, slot)` instruction
    /// from the owning function's slot tables and unique closure parents.
    pub(crate) fn lexical_binding_name<'a>(
        &'a self,
        functions: &'a [Function],
        owner: usize,
    ) -> Option<&'a str> {
        let (depth, slot) = match self {
            Self::LoadLocal(depth, slot) | Self::SetLocal(depth, slot) => (*depth, *slot),
            _ => return None,
        };
        let mut current = owner;
        for level in 0..=depth {
            let slots = functions.get(current)?.param_slots.as_deref()?;
            if level == depth {
                return slots.get(slot as usize).map(String::as_str);
            }
            current = lexical_parent(functions, current)?;
        }
        None
    }

    fn try_copy(&self, cancellation: &crate::Cancellation) -> Result<Self> {
        cancellation.check()?;
        Ok(match self {
            Self::NativeHost(index) => Self::NativeHost(*index),
            Self::Constant(value) => Self::Constant(value.copy_for_location(Some(cancellation))?),
            Self::SyntaxPlan(plan) => {
                Self::SyntaxPlan(crate::syntax::syntax_box(plan.try_copy(cancellation)?)?)
            }
            Self::Builtin(name) => Self::Builtin(name),
            Self::InvokeLibrary { library, function } => Self::InvokeLibrary {
                library: *library,
                function: *function,
            },
            Self::Load(name) => Self::Load(crate::syntax::identifier_text(name)?),
            Self::LoadLocal(depth, slot) => Self::LoadLocal(*depth, *slot),
            Self::Standard(name) => Self::Standard(crate::syntax::identifier_text(name)?),
            Self::Declare(name) => Self::Declare(crate::syntax::identifier_text(name)?),
            Self::Define(name) => Self::Define(crate::syntax::identifier_text(name)?),
            Self::Initialize(name) => Self::Initialize(crate::syntax::identifier_text(name)?),
            Self::Set(name) => Self::Set(crate::syntax::identifier_text(name)?),
            Self::SetLocal(depth, slot) => Self::SetLocal(*depth, *slot),
            Self::Pop => Self::Pop,
            Self::Dup => Self::Dup,
            Self::Swap => Self::Swap,
            Self::CaseLambda(count) => Self::CaseLambda(*count),
            Self::CaseMatch(values) => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(values.len())
                    .map_err(|_| Error::allocation_failed("Cannot copy bytecode operands"))?;
                for value in values {
                    copy.push(value.copy_for_location(Some(cancellation))?);
                }
                Self::CaseMatch(copy)
            }
            Self::BindValues {
                function,
                groups,
                tail,
            } => Self::BindValues {
                function: *function,
                groups: groups.clone(),
                tail: *tail,
            },
            Self::Jump(target) => Self::Jump(*target),
            Self::JumpFalse(target) => Self::JumpFalse(*target),
            Self::Closure(function) => Self::Closure(*function),
            Self::Call(count, tail) => Self::Call(*count, *tail),
            Self::Return => Self::Return,
        })
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TraceScope {
    #[default]
    Program,
    Interaction,
    Body,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Function {
    pub trace_scope: TraceScope,
    pub name: String,
    pub params: Vec<String>,
    pub rest: Option<String>,
    /// Populated by the lexical-slot pass when this function allocates a pure
    /// fixed-slot `Object::LexicalEnv` frame (zero per-call AVL/String alloc).
    pub param_slots: Option<triomphe::Arc<Vec<String>>>,
    pub code: Instructions,
    pub locations: Vec<Option<crate::SourceSpan>>,
    pub lexical_depths: Vec<Option<usize>>,
    // 槽名到源码名的映射随可见作用域增长。分页表让插入走可失败路径，
    // 拒绝时保留已登记的名字，编译请求可以在同一 VM 内重试。
    pub locals: crate::name_table::NameTable<String>,
}

fn lexical_parent(functions: &[Function], target: usize) -> Option<usize> {
    let mut parent = None;
    for (candidate, function) in functions.iter().enumerate() {
        for op in function.code.iter() {
            if let Op::Closure(child) = op
                && *child == target
            {
                match parent {
                    None => parent = Some(candidate),
                    Some(previous) if previous == candidate => {}
                    Some(_) => return None,
                }
            }
        }
    }
    parent
}
pub(crate) struct Program {
    pub functions: Vec<Function>,
    pub instructions: usize,
    pub realm: Realm,
    pub imports: Option<crate::libraries::SharedImports>,
    pub initializers: BTreeMap<usize, usize>,
    cancellation: crate::Cancellation,
    verification_budget: Option<crate::resources::ResourceBudget>,
    security: Option<triomphe::Arc<crate::EngineSecurityPolicy>>,
}
impl Program {
    pub(crate) fn from_compiled(
        functions: Vec<Function>,
        instructions: usize,
        realm: Realm,
        initializers: BTreeMap<usize, usize>,
        cancellation: crate::Cancellation,
        verification_budget: Option<crate::resources::ResourceBudget>,
        security: Option<triomphe::Arc<crate::EngineSecurityPolicy>>,
    ) -> Self {
        Self {
            functions,
            instructions,
            realm,
            imports: None,
            initializers,
            cancellation,
            verification_budget,
            security,
        }
    }

    #[cfg(test)]
    pub(crate) fn verify(&self) -> Result<()> {
        crate::arithmetic_slice::finish(self.verify_sliced(core::num::NonZeroUsize::MAX))
    }

    async fn verify_sliced(&self, steps: core::num::NonZeroUsize) -> Result<()> {
        verifier::verify_sliced(
            &self.functions,
            &self.cancellation,
            self.verification_budget.as_ref(),
            steps,
            self.security.as_deref(),
        )
        .await
    }
}
pub(crate) struct Compiler<'a> {
    interactive: bool,
    transformer_input: Option<String>,
    location: Option<crate::SourceSpan>,
    epoch: usize,
    functions: Vec<Function>,
    scopes: Vec<ScopeBindings<String>>,
    // 当前作用域已登记到哪个函数。作用域栈或内部绑定变化后重新登记。
    locals_function: Option<usize>,
    limits: &'a Limits,
    count: usize,
    recursion: usize,
    nesting: usize,
    identifiers: OrderedBindings<String, ()>,
    pub(crate) introductions: OrderedBindings<String, (String, String)>,
    introduction_contexts: crate::name_table::NameTable<triomphe::Arc<crate::syntax::Context>>,
    fresh: usize,
    expansion_work: usize,
    macro_expansions: usize,
    binding_uses: Vec<ExpansionUses>,
    record_scopes: Vec<RecordScope>,
    imports: Option<crate::libraries::SharedImports>,
    globals: SharedNames<()>,
    global_slots: BTreeMap<String, String>,
    namespace: Option<String>,
    pub(crate) realm: Realm,
    loading: BTreeSet<usize>,
    macro_scopes: Vec<SyntaxScope>,
    macros: MacroSlots,
    pattern_scopes: Vec<crate::name_table::NameTable<(String, usize)>>,
    expansion: &'a mut Expansion,
    transformer_depth: usize,
    initializers: BTreeMap<usize, usize>,
    executor: Option<&'a mut crate::vm::Vm>,
    reentrant: bool,
}

fn error(message: &str) -> Error {
    Error::try_message(ErrorKind::Compile, message)
}
fn symbol(d: &Datum) -> Result<String> {
    let name = d.as_symbol().ok_or_else(|| error("Expected identifier"))?;
    crate::syntax::identifier_text(name)
}
fn list(xs: Vec<Datum>) -> Datum {
    Datum::list(xs)
}
/// 每次编译都以一个函数槽开始。该槽的存储也要可失败，
/// 这样拒绝分配时不会中止宿主进程，调用方可以重试同一请求。
fn initial_function_table(interactive: bool) -> Result<Vec<Function>> {
    let mut functions = Vec::new();
    functions
        .try_reserve_exact(1)
        .map_err(|_| Error::allocation_failed("Cannot allocate compiler function table"))?;
    functions.push(Function {
        trace_scope: if interactive {
            TraceScope::Interaction
        } else {
            TraceScope::Program
        },
        ..Function::default()
    });
    Ok(functions)
}
/// 单元素容器同样需要可失败准备，避免初始作用域在低内存时中止宿主。
fn single_item<T>(item: T, diagnostic: &'static str) -> Result<Vec<T>> {
    let mut items = Vec::new();
    items
        .try_reserve_exact(1)
        .map_err(|_| Error::allocation_failed(diagnostic))?;
    items.push(item);
    Ok(items)
}
fn s(name: &str) -> Datum {
    Datum::symbol(name)
}
fn core_form(name: &'static str) -> Datum {
    Datum::Core(name)
}
fn used_name(datum: &Datum) -> &str {
    let used = match datum {
        Datum::List(items, _, _) if items.first().and_then(Datum::as_symbol) == Some("set!") => {
            items.get(1)
        }
        Datum::List(items, _, _) => items.first(),
        _ => Some(datum),
    };
    match used {
        Some(Datum::Identifier(id)) => &id.name,
        Some(Datum::Symbol(name, _)) => name,
        _ => "#<syntax>",
    }
}

// 输入被库提取和语法构造复制前，显式遍历并预留拥有数据及临时栈的费用。
fn reserve_input_nodes<'a>(
    roots: impl Iterator<Item = &'a RuntimeDatum>,
    budget: &crate::resources::ResourceBudget,
    cancellation: &crate::Cancellation,
) -> Result<()> {
    crate::arithmetic_slice::finish(reserve_input_nodes_sliced(
        roots,
        budget,
        cancellation,
        core::num::NonZeroUsize::MAX,
    ))
}

// 验证和安装各自按宿主提供的步数让出。让出本身不扣语言工作配额。
pub(crate) struct CompileSlice {
    steps: core::num::NonZeroUsize,
    remaining: usize,
}

impl CompileSlice {
    pub(crate) fn new(steps: core::num::NonZeroUsize) -> Self {
        Self {
            steps,
            remaining: steps.get(),
        }
    }
    pub(crate) async fn step(&mut self, cancellation: &crate::Cancellation) -> Result<()> {
        if self.remaining == 0 {
            yield_to_host().await;
            cancellation.check()?;
            self.remaining = self.steps.get();
        }
        self.remaining -= 1;
        Ok(())
    }
}

pub(crate) async fn yield_to_host() {
    let mut yielded = false;
    core::future::poll_fn(|context| {
        if yielded {
            core::task::Poll::Ready(())
        } else {
            yielded = true;
            context.waker().wake_by_ref();
            core::task::Poll::Pending
        }
    })
    .await
}

async fn reserve_located_inputs(
    nodes: &[crate::LocatedDatum],
    expansion: &Expansion,
    steps: core::num::NonZeroUsize,
) -> Result<()> {
    reserve_input_values_sliced(nodes.iter().map(|node| &node.value), expansion, steps).await
}

async fn reserve_input_values_sliced<'a>(
    values: impl Iterator<Item = &'a RuntimeDatum>,
    expansion: &Expansion,
    steps: core::num::NonZeroUsize,
) -> Result<()> {
    expansion.cancellation.check()?;
    if let Some(budget) = &expansion.budget {
        reserve_input_nodes_sliced(values, budget, &expansion.cancellation, steps).await?;
    }
    Ok(())
}

async fn reserve_input_nodes_sliced<'a>(
    roots: impl Iterator<Item = &'a RuntimeDatum>,
    budget: &crate::resources::ResourceBudget,
    cancellation: &crate::Cancellation,
    steps: core::num::NonZeroUsize,
) -> Result<()> {
    walk_input_nodes(roots, Some(budget), cancellation, steps, |datum| {
        let (bytes, work) = match datum {
            RuntimeDatum::Number(number) => {
                let bytes = number.bytes() as u64;
                (bytes.saturating_mul(4), 1 + bytes.div_ceil(4))
            }
            RuntimeDatum::String(text) | RuntimeDatum::Symbol(text) => {
                ((text.len() as u64).saturating_mul(4), text.len() as u64)
            }
            RuntimeDatum::Bytevector(bytes) => {
                ((bytes.len() as u64).saturating_mul(3), bytes.len() as u64)
            }
            RuntimeDatum::List(items, _) | RuntimeDatum::Vector(items) => (
                (items.len() as u64)
                    .saturating_mul(core::mem::size_of::<RuntimeDatum>() as u64)
                    .saturating_mul(3),
                1,
            ),
            _ => (0, 1),
        };
        budget.reserve(bytes.saturating_add(128), 0, 0, work.max(1))
    })
    .await
}

async fn walk_input_nodes<'a>(
    mut roots: impl Iterator<Item = &'a RuntimeDatum>,
    stack_budget: Option<&crate::resources::ResourceBudget>,
    cancellation: &crate::Cancellation,
    steps: core::num::NonZeroUsize,
    mut visit: impl FnMut(&RuntimeDatum) -> Result<()>,
) -> Result<()> {
    enum InputFrame<'a> {
        Items(core::slice::Iter<'a, RuntimeDatum>),
        Item(&'a RuntimeDatum),
    }
    let mut pending = Vec::new();
    let reserve_stack = |pending: &mut Vec<InputFrame<'_>>, count: usize| -> Result<()> {
        if let Some(budget) = stack_budget {
            budget.reserve(
                (count * core::mem::size_of::<InputFrame<'_>>()) as u64,
                0,
                0,
                count as u64,
            )?;
        }
        pending
            .try_reserve(count)
            .map_err(|_| Error::allocation_failed("Compiler input work allocation failed"))
    };
    reserve_stack(&mut pending, 1)?;
    let mut remaining = steps.get();
    loop {
        if remaining == 0 {
            yield_to_host().await;
            remaining = steps.get();
        }
        remaining -= 1;
        cancellation.check()?;
        let datum = match pending.last_mut() {
            None => match roots.next() {
                Some(datum) => datum,
                None => break,
            },
            Some(InputFrame::Items(items)) => match items.next() {
                Some(datum) => datum,
                None => {
                    pending.pop();
                    continue;
                }
            },
            Some(InputFrame::Item(datum)) => {
                let datum = *datum;
                pending.pop();
                datum
            }
        };
        visit(datum)?;
        match datum {
            RuntimeDatum::List(items, tail) => {
                reserve_stack(&mut pending, 1 + usize::from(tail.is_some()))?;
                if let Some(tail) = tail {
                    pending.push(InputFrame::Item(tail));
                }
                pending.push(InputFrame::Items(items.iter()));
            }
            RuntimeDatum::Vector(items) => {
                reserve_stack(&mut pending, 1)?;
                pending.push(InputFrame::Items(items.iter()));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn compile_libraries(
    limits: &Limits,
    sources: &[crate::LocatedDatum],
    expansion: &mut Expansion,
    native: &[crate::NativeLibrary],
) -> Result<Program> {
    crate::arithmetic_slice::finish(compile_libraries_sliced(
        limits,
        sources,
        expansion,
        native,
        core::num::NonZeroUsize::MAX,
    ))
}

pub(crate) async fn compile_libraries_sliced(
    limits: &Limits,
    sources: &[crate::LocatedDatum],
    expansion: &mut Expansion,
    native: &[crate::NativeLibrary],
    steps: core::num::NonZeroUsize,
) -> Result<Program> {
    reserve_located_inputs(&expansion.locations, expansion, steps).await?;
    reserve_located_inputs(sources, expansion, steps).await?;
    let mut realm = Realm {
        library_set: expansion.library_set.clone(),
        ..Realm::try_default()?
    };
    realm.add_native_libraries(native, expansion, steps).await?;
    realm.add_libraries(sources, expansion, steps).await?;
    let forms = realm
        .add_libraries(&expansion.locations, expansion, steps)
        .await?;
    compile_with_imports_sliced(
        &forms,
        limits,
        None,
        (CompileMode::Program, steps),
        realm,
        expansion,
        None,
    )
    .await
}
#[cfg(test)]
pub(crate) fn compile_interaction(
    limits: &Limits,
    realm: Realm,
    sources: &[crate::LocatedDatum],
    native: &[crate::NativeLibrary],
    expansion: &mut Expansion,
) -> Result<Program> {
    crate::arithmetic_slice::finish(compile_interaction_sliced(
        limits,
        realm,
        sources,
        native,
        expansion,
        core::num::NonZeroUsize::MAX,
    ))
}

pub(crate) async fn compile_interaction_sliced(
    limits: &Limits,
    mut realm: Realm,
    sources: &[crate::LocatedDatum],
    native: &[crate::NativeLibrary],
    expansion: &mut Expansion,
    steps: core::num::NonZeroUsize,
) -> Result<Program> {
    reserve_located_inputs(&expansion.locations, expansion, steps).await?;
    let fresh_sources = &sources[realm.registered_source_forms..];
    if realm.interaction.is_none() || !fresh_sources.is_empty() {
        reserve_located_inputs(fresh_sources, expansion, steps).await?;
        if realm.interaction.is_none() {
            realm.add_native_libraries(native, expansion, steps).await?;
        }
        realm.add_libraries(fresh_sources, expansion, steps).await?;
        realm.registered_source_forms = sources.len();
    }
    if realm.interaction.is_none() {
        let mut bindings = InteractionBindings::default();
        if !realm.library_set.is_full() {
            bindings.imports = crate::libraries::share_imports(
                realm
                    .library_set
                    .implicit_imports(&expansion.cancellation)?,
            )?;
        } else {
            for name in [
                &["rnrs"][..],
                &["rnrs", "r5rs"],
                &["rnrs", "eval"],
                &["rnrs", "mutable-pairs"],
                &["rnrs", "mutable-strings"],
            ] {
                let mut parts = Vec::new();
                parts
                    .try_reserve_exact(name.len())
                    .map_err(|_| Error::allocation_failed("Cannot allocate interaction import"))?;
                for part in name {
                    parts.push(RuntimeDatum::Symbol(crate::syntax::identifier_text(part)?));
                }
                let spec = RuntimeDatum::list(parts);
                triomphe::Arc::make_mut(&mut bindings.imports).try_extend(
                    crate::libraries::import_set(&spec, 0, &expansion.cancellation)?,
                )?;
            }
        }
        realm.interaction = Some(bindings.publish(expansion)?);
    }
    let forms = realm
        .add_libraries(&expansion.locations, expansion, steps)
        .await?;
    compile_with_imports_sliced(
        &forms,
        limits,
        None,
        (CompileMode::Interaction, steps),
        realm,
        expansion,
        None,
    )
    .await
}
pub(crate) fn compile_expression(
    form: &RuntimeDatum,
    limits: &Limits,
    imports: crate::libraries::SharedImports,
    realm: Realm,
    expansion: &mut Expansion,
    executor: Option<&mut crate::vm::Vm>,
) -> Result<Program> {
    compile_with_imports(
        core::slice::from_ref(form),
        limits,
        Some(imports),
        CompileMode::Expression,
        realm,
        expansion,
        executor,
    )
}
pub(crate) fn compile_environment(
    specs: Vec<RuntimeDatum>,
    limits: &Limits,
    realm: Realm,
    expansion: &mut Expansion,
    executor: Option<&mut crate::vm::Vm>,
) -> Result<Program> {
    let mut form = RuntimeDatum::Vector(specs);
    let mut executor = executor;
    let result = (|| {
        let RuntimeDatum::Vector(items) = &mut form else {
            unreachable!()
        };
        let import = RuntimeDatum::Symbol(Compiler::copy_mark_text("import")?);
        items
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot retain environment import form"))?;
        items.insert(0, import);
        form = RuntimeDatum::list(core::mem::take(items));
        compile_with_imports(
            core::slice::from_ref(&form),
            limits,
            None,
            CompileMode::Environment,
            realm,
            expansion,
            executor.as_deref_mut(),
        )
    })();
    if let Some(vm) = executor {
        vm.retire_evaluation_input(form);
    } else {
        drop(syntax_rules::retirement::RetiredSyntax::runtime(form));
    }
    result
}

enum CompileMode {
    Environment,
    Program,
    Expression,
    Interaction,
}
fn compile_with_imports(
    forms: &[RuntimeDatum],
    limits: &Limits,
    imports: Option<crate::libraries::SharedImports>,
    mode: CompileMode,
    realm: Realm,
    expansion: &mut Expansion,
    executor: Option<&mut crate::vm::Vm>,
) -> Result<Program> {
    crate::arithmetic_slice::finish(compile_with_imports_sliced(
        forms,
        limits,
        imports,
        (mode, core::num::NonZeroUsize::MAX),
        realm,
        expansion,
        executor,
    ))
}
async fn collect_identifiers_sliced(
    forms: &[RuntimeDatum],
    names: &mut OrderedBindings<String, ()>,
    expansion: &Expansion,
    steps: core::num::NonZeroUsize,
) -> Result<()> {
    walk_input_nodes(
        forms.iter(),
        expansion.budget.as_ref(),
        &expansion.cancellation,
        steps,
        |datum| {
            if let RuntimeDatum::Symbol(name) = datum {
                if names.get(name).is_none() {
                    names.insert_owned(Compiler::copy_mark_text(name)?, ())?;
                }
            }
            Ok(())
        },
    )
    .await
}

async fn compile_with_imports_sliced(
    forms: &[RuntimeDatum],
    limits: &Limits,
    imports: Option<crate::libraries::SharedImports>,
    schedule: (CompileMode, core::num::NonZeroUsize),
    mut realm: Realm,
    expansion: &mut Expansion,
    executor: Option<&mut crate::vm::Vm>,
) -> Result<Program> {
    let (mode, steps) = schedule;
    expansion.cancellation.check()?;
    reserve_input_values_sliced(forms.iter(), expansion, steps).await?;
    let expression = matches!(mode, CompileMode::Expression);
    let interactive = matches!(mode, CompileMode::Interaction);
    expansion.epoch = expansion
        .epoch
        .checked_add(1)
        .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Expansion identity exhausted"))?;
    let macros = core::mem::take(&mut realm.macros);
    let session = if interactive {
        realm
            .interaction
            .take()
            .map(|s| InteractionBindings::resume(s, expansion))
            .transpose()?
    } else {
        None
    };
    let mut c = Compiler {
        interactive,
        transformer_input: None,
        location: None,
        epoch: expansion.epoch,
        functions: initial_function_table(interactive)?,
        scopes: Vec::new(),
        locals_function: None,
        limits,
        count: 0,
        recursion: 0,
        nesting: 0,
        identifiers: OrderedBindings::default(),
        introductions: OrderedBindings::default(),
        introduction_contexts: crate::name_table::NameTable::new(),
        fresh: 0,
        expansion_work: 0,
        macro_expansions: 0,
        binding_uses: Vec::new(),
        imports,
        globals: SharedNames::default(),
        global_slots: BTreeMap::new(),
        namespace: None,
        realm,
        loading: BTreeSet::new(),
        macro_scopes: single_item(
            SyntaxScope::default(),
            "Cannot allocate compiler macro scope",
        )?,
        macros,
        pattern_scopes: Vec::new(),
        expansion,
        transformer_depth: 0,
        initializers: BTreeMap::new(),
        reentrant: executor.is_some(),
        executor,
        record_scopes: single_item(
            RecordScope::default(),
            "Cannot allocate compiler record scope",
        )?,
    };
    if let Some(session) = session {
        c.imports = Some(session.imports);
        c.fresh = session.next_generated_identifier;
        c.globals = session.globals;
        c.macro_scopes[0] = session.syntax;
        c.record_scopes[0] = session.records;
    }
    c.record_scopes[0].include_conditions(c.expansion)?;
    let syntax = input_syntax::program(
        forms,
        &c.expansion.locations,
        !expression && !matches!(mode, CompileMode::Environment),
        steps,
        &c.expansion.cancellation,
    )
    .await?;
    if !expression {
        let incoming = c.resolve_import_forms(
            forms,
            &syntax,
            0,
            &crate::libraries::ResolutionWork::default(),
        )?;
        if interactive {
            if let Some(incoming) = incoming.filter(|entries| !entries.is_empty()) {
                let imports =
                    InteractionBindings::mutable_imports(c.imports.as_mut().unwrap(), c.expansion)?;
                for (name, binding) in incoming {
                    crate::libraries::insert(imports, name, binding)?;
                }
            }
        } else {
            c.imports = incoming.map(crate::libraries::share_imports).transpose()?;
        }
    }
    if let Some(imports) = &c.imports {
        if !interactive {
            c.record_scopes[0] = RecordScope::default();
        }
        for (name, binding) in imports.iter() {
            c.expansion.cancellation.check()?;
            if let Some(budget) = &c.expansion.budget {
                budget.work(1)?;
            }
            c.realm
                .import_record(name, binding, &mut c.record_scopes[0], c.expansion)?;
        }
    }
    collect_identifiers_sliced(forms, &mut c.identifiers, c.expansion, steps).await?;
    if expression {
        c.expr(0, &syntax[0], true, 0)?;
    } else {
        c.body_region_sliced(0, &syntax, false, steps).await?;
    }
    c.emit(0, Op::Return)?;
    c.validate_frozen(steps).await?;
    if interactive {
        let next = InteractionBindings {
            next_generated_identifier: c.fresh,
            imports: c.imports.take().unwrap_or_default(),
            globals: c.globals,
            syntax: core::mem::take(&mut c.macro_scopes[0]),
            records: core::mem::take(&mut c.record_scopes[0]),
        };
        c.realm.interaction = Some(next.publish(c.expansion)?);
    }
    c.realm.macros = c.macros;
    optimize_lexical_slots(&mut c.functions, &c.expansion.cancellation)?;
    let program = Program {
        functions: c.functions,
        instructions: c.count,
        realm: c.realm,
        imports: c.imports,
        initializers: c.initializers,
        cancellation: c.expansion.cancellation.clone(),
        verification_budget: c.expansion.budget.clone(),
        security: c.expansion.security.clone(),
    };
    program.verify_sliced(steps).await?;
    Ok(program)
}

/// P3-4 Lexical slot addressing pass: converts statically-resolved lexical
/// parameter reads/writes into O(1) `Op::LoadLocal(depth, slot)` and
/// `Op::SetLocal(depth, slot)` targeting contiguous `Object::LexicalEnv` frames.
fn optimize_lexical_slots(
    functions: &mut [Function],
    cancellation: &crate::Cancellation,
) -> Result<()> {
    let n = functions.len();
    if n <= 1 {
        return Ok(());
    }
    let mut blocked = Vec::new();
    blocked
        .try_reserve_exact(n)
        .map_err(|_| Error::allocation_failed("Lexical pass allocation failed"))?;
    blocked.resize(n, false);
    blocked[0] = true;
    // Track single lexical parent for each closure function.
    // None = unknown, Some(Some(p)) = unique parent p, Some(None) = ambiguous.
    let mut parent_of: Vec<Option<Option<usize>>> = Vec::new();
    parent_of
        .try_reserve_exact(n)
        .map_err(|_| Error::allocation_failed("Lexical pass allocation failed"))?;
    parent_of.resize(n, None);
    for (fid, func) in functions.iter().enumerate() {
        cancellation.check()?;
        for op in func.code.iter() {
            match op {
                Op::Declare(_) | Op::Define(_) | Op::Initialize(_) => {
                    blocked[fid] = true;
                }
                Op::InvokeLibrary { function, .. } => {
                    blocked[fid] = true;
                    if let Some(target) = function
                        && *target < n
                    {
                        blocked[*target] = true;
                        parent_of[*target] = Some(None);
                    }
                }
                Op::BindValues { function: target, .. } => {
                    if *target < n {
                        blocked[*target] = true;
                        parent_of[*target] = Some(None);
                    }
                }
                Op::Closure(target) => {
                    if *target < n {
                        parent_of[*target] = match parent_of[*target] {
                            None => Some(Some(fid)),
                            Some(Some(prev)) if prev == fid => Some(Some(fid)),
                            _ => Some(None),
                        };
                    }
                }
                _ => {}
            }
        }
    }

    // Populate `param_slots` for every pure lexical-parameter function.
    for (fid, func) in functions.iter_mut().enumerate() {
        cancellation.check()?;
        if blocked[fid] {
            continue;
        }
        let total = func.params.len() + usize::from(func.rest.is_some());
        if total == 0 || total > u16::MAX as usize {
            continue;
        }
        let mut names = Vec::new();
        names
            .try_reserve_exact(total)
            .map_err(|_| Error::allocation_failed("Lexical slot table allocation failed"))?;
        let mut duplicate = false;
        for p in func.params.iter().chain(func.rest.iter()) {
            if names.iter().any(|existing: &String| existing == p) {
                duplicate = true;
                break;
            }
            names.push(crate::syntax::identifier_text(p)?);
        }
        if !duplicate {
            func.param_slots = Some(
                triomphe::Arc::try_new(names)
                    .map_err(|_| Error::allocation_failed("Lexical slot Arc allocation failed"))?,
            );
        }
    }

    // Collect read-only snapshot of slot tables so we can rewrite ops safely.
    let mut slot_tables: Vec<Option<triomphe::Arc<Vec<String>>>> = Vec::new();
    slot_tables
        .try_reserve_exact(n)
        .map_err(|_| Error::allocation_failed("Lexical pass allocation failed"))?;
    for f in functions.iter() {
        slot_tables.push(f.param_slots.clone());
    }

    let resolve = |start_fid: usize, name: &str| -> Option<(u16, u16)> {
        if name.starts_with("\0library:") {
            return None;
        }
        let mut cur = start_fid;
        let mut depth: u16 = 0;
        loop {
            let slots = slot_tables[cur].as_ref()?;
            if let Some(pos) = slots.iter().position(|s| s == name) {
                return Some((depth, pos as u16));
            }
            let Some(Some(parent)) = parent_of[cur] else {
                return None;
            };
            depth = depth.checked_add(1)?;
            cur = parent;
        }
    };

    for (fid, func) in functions.iter_mut().enumerate() {
        if slot_tables[fid].is_none() {
            continue;
        }
        cancellation.check()?;
        let has_rewrite = func.code.iter().any(|op| match op {
            Op::Load(name) | Op::Set(name) => resolve(fid, name).is_some(),
            _ => false,
        });
        if !has_rewrite {
            continue;
        }
        for op in func.code.try_as_mut_slice(cancellation)? {
            match op {
                Op::Load(name) => {
                    if let Some((depth, slot)) = resolve(fid, name) {
                        *op = Op::LoadLocal(depth, slot);
                    }
                }
                Op::Set(name) => {
                    if let Some((depth, slot)) = resolve(fid, name) {
                        *op = Op::SetLocal(depth, slot);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
impl Compiler<'_> {
    fn ensure_binding_region(&mut self) -> Result<()> {
        let scope = self.macro_scopes.last_mut().unwrap();
        if scope.region.is_none() {
            let mut bindings = realm_bindings::BindingRegion::default();
            let expected = scope
                .bindings
                .len()
                .saturating_add(scope.runtime.map_or(0, |i| self.scopes[i].len()));
            for (key, id) in scope.bindings.iter() {
                realm_bindings::reserve_region_entry(self.expansion, key, 0)?;
                bindings.insert_with_hint(
                    crate::syntax::identifier_text(key)?,
                    IdentifierBinding::Macro(*id),
                    expected,
                )?;
            }
            if let Some(index) = scope.runtime {
                for (key, slot) in self.scopes[index].iter() {
                    realm_bindings::reserve_region_entry(self.expansion, key, slot.len())?;
                    bindings.insert_with_hint(
                        crate::syntax::identifier_text(key)?,
                        IdentifierBinding::Runtime(crate::syntax::identifier_text(slot)?),
                        expected,
                    )?;
                }
            }
            scope.region = Some(self.realm.append_region(bindings, self.expansion)?);
        }
        Ok(())
    }
    fn definition_reference(&self, datum: &Datum) -> Result<Option<DefinitionReference>> {
        if let Datum::Identifier(id) = datum {
            syntax_rules::copy_work::charge(
                self,
                0,
                id.definition.as_ref().map_or(0, |r| r.regions.len()) as u64,
            )?;
            let current = self.identifier_binding_ref(datum);
            let original = self
                .realm
                .resolve_identifier_ref(id)
                .map_name(String::as_str);
            let same = match (current, original) {
                (ResolvedBinding::Runtime(a), ResolvedBinding::Runtime(b))
                | (ResolvedBinding::Standard(a), ResolvedBinding::Standard(b))
                | (ResolvedBinding::Syntax(a), ResolvedBinding::Syntax(b))
                | (ResolvedBinding::Unbound(a), ResolvedBinding::Unbound(b)) => {
                    if core::ptr::eq(a, b) {
                        true
                    } else if a.len() != b.len() {
                        false
                    } else {
                        syntax_rules::copy_work::charge(self, 0, a.len() as u64)?;
                        a == b
                    }
                }
                (ResolvedBinding::Macro(a), ResolvedBinding::Macro(b)) => a == b,
                _ => false,
            };
            if same {
                if let Some(origin) = &id.definition {
                    syntax_rules::copy_work::definition(self, origin)?;
                }
                return id
                    .definition
                    .as_ref()
                    .map(|origin| crate::syntax::copy_definition((&origin.key, &origin.regions)))
                    .transpose();
            }
        }
        datum
            .as_symbol()
            .map(|key| self.lexical_definition_reference(key))
            .transpose()
    }

    fn lexical_definition_reference(&self, key: &str) -> Result<DefinitionReference> {
        syntax_rules::copy_work::text(self, key)?;
        Ok(DefinitionReference {
            regions: self.active_definition_regions()?,
            key: crate::syntax::identifier_text(key)?,
        })
    }

    fn active_definition_regions(&self) -> Result<Vec<usize>> {
        syntax_rules::copy_work::charge(
            self,
            0,
            (self.macro_scopes.len() as u64).saturating_mul(2),
        )?;
        let active = self
            .macro_scopes
            .iter()
            .rev()
            .filter_map(|scope| scope.region);
        let count = active.clone().count();
        syntax_rules::copy_work::charge(
            self,
            count.saturating_mul(core::mem::size_of::<usize>()) as u64,
            0,
        )?;
        let mut regions = Vec::new();
        regions
            .try_reserve_exact(count)
            .map_err(|_| Error::allocation_failed("Cannot reserve definition regions"))?;
        regions.extend(active);
        Ok(regions)
    }
    fn remember_region_binding(
        &mut self,
        key: &str,
        binding: IdentifierBinding,
        runtime: bool,
    ) -> Result<()> {
        let scope = if runtime {
            self.macro_scopes
                .iter()
                .rev()
                .find(|scope| scope.runtime == self.scopes.len().checked_sub(1))
                .unwrap()
        } else {
            self.macro_scopes.last().unwrap()
        };
        if let Some(region) = scope.region {
            self.realm
                .set_region_binding(region, key, binding, self.expansion)?;
        }
        Ok(())
    }
    fn remember_expansion_use(&mut self, datum: &Datum) -> Result<()> {
        use syntax_rules::copy_work;
        let Some(key) = datum.as_symbol() else {
            return Ok(());
        };
        self.expansion.cancellation.check()?;
        if self.binding_uses.is_empty() {
            return Ok(());
        }
        let name = if let Datum::Identifier(id) = datum {
            id.name.as_str()
        } else {
            key
        };
        let binding = self.identifier_binding_ref(datum);
        let mut additions = Vec::new();
        additions
            .try_reserve(self.binding_uses.len())
            .map_err(|_| Error::allocation_failed("Cannot retain expansion use index"))?;
        for (index, uses) in self.binding_uses.iter().enumerate() {
            copy_work::charge(self, 0, 1 + key.len() as u64)?;
            if !uses.names.contains_key(key) && !self.local_expansion_binding(uses, &binding)? {
                copy_work::entry(self, key)?;
                copy_work::text(self, name)?;
                copy_work::reserve_slots(self, &mut additions, 1)?;
                additions.push(index);
            }
        }
        // Complete reservations across all enclosing bodies before recording any use.
        for index in additions {
            self.binding_uses[index].names.try_set(
                crate::syntax::identifier_text(key)?,
                crate::syntax::identifier_text(name)?,
                "Cannot record expansion use",
            )?;
        }
        Ok(())
    }
    fn local_expansion_binding(
        &self,
        uses: &ExpansionUses,
        binding: &ResolvedBinding<&str>,
    ) -> Result<bool> {
        use syntax_rules::copy_work;
        match binding {
            ResolvedBinding::Runtime(slot) => {
                for scope in self.scopes.iter().skip(uses.runtime_depth) {
                    copy_work::charge(self, 0, 1)?;
                    for value in scope.values() {
                        let compared = if value.len() == slot.len() {
                            value.len()
                        } else {
                            0
                        };
                        copy_work::charge(self, 0, 1 + compared as u64)?;
                        if value == *slot {
                            return Ok(true);
                        }
                    }
                }
            }
            ResolvedBinding::Macro(id) => {
                for scope in self.macro_scopes.iter().skip(uses.macro_depth) {
                    copy_work::charge(self, 0, 1)?;
                    for value in scope.bindings.values() {
                        copy_work::charge(self, 0, 1)?;
                        if value == id {
                            return Ok(true);
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(false)
    }
    fn check_expansion_binding_change(&self, key: &str) -> Result<()> {
        for uses in &self.binding_uses {
            if uses.runtime_depth == self.scopes.len() {
                if let Some(name) = uses.names.get(key) {
                    return Err(Error::try_formatted_message(
                        ErrorKind::Syntax,
                        format_args!(
                            "Definition changes an identifier already used during expansion: {name}"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
    fn syntax_context_for(&self, datum: &Datum) -> Result<crate::syntax::Context> {
        self.expansion.cancellation.check()?;
        if let Datum::Identifier(id) = datum {
            if let Some(reference) = &id.reference {
                reference
                    .context
                    .reserve_copy(self.expansion.budget.as_ref())?;
                return Ok((*reference.context).clone());
            }
        }
        fn group<'a>(c: &'a Compiler<'_>, d: &Datum) -> Result<Option<&'a str>> {
            syntax_rules::copy_work::charge(c, 0, 1)?;
            Ok(match d {
                Datum::Identifier(id) => c
                    .introductions
                    .get(&id.key)
                    .map(|(_, group)| group.as_str()),
                Datum::List(items, _, _) | Datum::Vector(items, _) => {
                    for child in items {
                        if let Some(found) = group(c, child)? {
                            return Ok(Some(found));
                        }
                    }
                    if let Datum::List(_, Some(tail), _) = d {
                        return group(c, tail);
                    }
                    None
                }
                _ => None,
            })
        }
        let introduction = if self.introductions.is_empty() {
            None
        } else {
            group(self, datum)?
        };
        let mut context = if let Some(context) =
            introduction.and_then(|group| self.introduction_contexts.get(group))
        {
            context.reserve_copy(self.expansion.budget.as_ref())?;
            (**context).clone()
        } else {
            self.syntax_context()?
        };
        if let Some(group) = introduction {
            for (key, (name, origin)) in self.introductions.iter() {
                let compared = if origin.len() == group.len() {
                    group.len()
                } else {
                    0
                };
                syntax_rules::copy_work::charge(self, 0, 1 + (compared as u64).div_ceil(32))?;
                if origin == group {
                    let binding = self.scoped_binding_ref(key, None);
                    if !matches!(binding, ResolvedBinding::Unbound(_)) {
                        let binding = self.owned_resolved_binding(binding)?;
                        syntax_rules::copy_work::entry(self, name)?;
                        syntax_rules::copy_work::entry(self, name)?;
                        context.bindings.insert(name.clone(), binding);
                        context
                            .definition_references
                            .insert(name.clone(), self.lexical_definition_reference(key)?);
                    }
                }
            }
        }
        Ok(context)
    }
    fn syntax_context(&self) -> Result<crate::syntax::Context> {
        use syntax_rules::copy_work;
        self.expansion.cancellation.check()?;
        // 显式导入时，能解析的名字全部出现在导入表或当前作用域中。
        let implicit_names = self.imports.is_none().then_some(&self.identifiers);
        if let Some(budget) = &self.expansion.budget {
            let entries = implicit_names
                .map_or(0, |names| names.iter().count())
                .saturating_add(self.globals.len())
                .saturating_add(self.scopes.iter().map(ScopeBindings::len).sum::<usize>())
                .saturating_add(
                    self.macro_scopes
                        .iter()
                        .map(|s| s.bindings.len())
                        .sum::<usize>(),
                );
            budget.reserve((entries as u64).saturating_mul(128), 0, 0, entries as u64)?;
        }
        let mut names = BTreeSet::new();
        if let Some(implicit) = implicit_names {
            names.extend(implicit.iter().map(|(name, ())| name));
        }
        names.extend(self.globals.keys());
        let mut local_slots = BTreeSet::new();
        for scope in &self.scopes {
            names.extend(scope.keys());
            for slot in scope.values() {
                if !local_slots.contains(slot) {
                    copy_work::text(self, slot)?;
                    local_slots.insert(slot.clone());
                }
            }
        }
        for scope in &self.macro_scopes {
            names.extend(scope.bindings.keys());
        }
        let mut bindings = BTreeMap::new();
        for name in names {
            let binding = self.scoped_binding_ref(name, None);
            if matches!(binding, ResolvedBinding::Unbound(_)) {
                continue;
            }
            copy_work::text(self, name)?;
            let binding = self.owned_resolved_binding(binding)?;
            bindings.insert(name.clone(), binding);
        }
        let mut records = BTreeMap::new();
        for scope in &self.record_scopes {
            copy_work::charge(self, 0, 1)?;
            for (name, pair) in scope.iter() {
                copy_work::entry(self, name)?;
                copy_work::text(self, &pair.0)?;
                copy_work::text(self, &pair.1)?;
                records.insert(name.clone(), pair.clone());
            }
        }
        Ok(crate::syntax::Context {
            imports: self.imports.clone(),
            // 普通名字取自身作 key，共用 definition_regions；有重命名的引入项另存。
            definition_references: BTreeMap::new(),
            bindings,
            local_slots,
            epoch: self.epoch,
            input: false,
            input_origin: None,
            records,
            definition_regions: self.active_definition_regions()?,
        })
    }
    fn syntax_datum(&mut self, datum: &Datum, depth: usize) -> Result<Datum> {
        use syntax_rules::copy_work;
        self.expansion_tick()?;
        if depth > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Syntax literal depth exceeded",
            ));
        }
        Ok(match datum {
            Datum::Symbol(..) | Datum::Identifier(_) => {
                let (name, key, reference) = match datum {
                    Datum::Symbol(name, _) => (name, name, None),
                    Datum::Identifier(id) => (&id.name, &id.key, id.reference.clone()),
                    _ => unreachable!(),
                };
                copy_work::charge(self, core::mem::size_of::<Identifier>() as u64, 1)?;
                copy_work::text(self, name)?;
                copy_work::text(self, key)?;
                let binding = self.owned_syntax_binding(datum)?;
                let definition = self.definition_reference(datum)?;
                Datum::Identifier(crate::syntax::syntax_box(Identifier {
                    name: crate::syntax::identifier_text(name)?,
                    key: crate::syntax::identifier_text(key)?,
                    binding,
                    reference,
                    definition,
                    source: datum.source().cloned(),
                })?)
            }
            Datum::List(items, tail, source) => {
                let items = self.syntax_items(items, depth + 1)?;
                let tail = if let Some(tail) = tail {
                    copy_work::charge(self, core::mem::size_of::<Datum>() as u64, 1)?;
                    Some(crate::syntax::syntax_box(
                        self.syntax_datum(tail, depth + 1)?,
                    )?)
                } else {
                    None
                };
                Datum::List(items, tail, source.clone())
            }
            Datum::Vector(items, source) => {
                Datum::Vector(self.syntax_items(items, depth + 1)?, source.clone())
            }
            Datum::Unspecified => Datum::Unspecified,
            Datum::Boolean(value, source) => Datum::Boolean(*value, source.clone()),
            Datum::Core(name) => Datum::Core(name),
            Datum::Builtin(name) => Datum::Builtin(name),
            _ => {
                copy_work::datum(self, datum)?;
                datum.copy_atom(&self.expansion.cancellation)?
            }
        })
    }
    fn syntax_items(&mut self, items: &[Datum], depth: usize) -> Result<Vec<Datum>> {
        let mut converted = Vec::new();
        syntax_rules::copy_work::reserve_slots(self, &mut converted, items.len())?;
        for item in items {
            converted.push(self.syntax_datum(item, depth)?);
        }
        Ok(converted)
    }
    fn owned_syntax_binding(&self, datum: &Datum) -> Result<IdentifierBinding> {
        self.owned_resolved_binding(self.identifier_binding_ref(datum))
    }
    fn owned_resolved_binding(&self, binding: ResolvedBinding<&str>) -> Result<IdentifierBinding> {
        match binding {
            ResolvedBinding::Runtime(s)
            | ResolvedBinding::Standard(s)
            | ResolvedBinding::Syntax(s)
            | ResolvedBinding::Unbound(s) => syntax_rules::copy_work::text(self, s)?,
            ResolvedBinding::Macro(_) => {}
        }
        crate::syntax::copy_binding(binding)
    }
    fn push_scope(&mut self, scope: impl IntoIterator<Item = String>) -> Result<()> {
        let mut cursor = self.fresh;
        let mut bindings = ScopeBindings::default();
        let names = scope.into_iter();
        let expected = names.size_hint().0;
        for name in names {
            if bindings.contains_key(&name) {
                return Err(error("Duplicate values binding"));
            }
            self.expansion
                .reserve_binding_entry(0, core::mem::size_of::<(String, String)>())?;
            bindings.insert_with_hint(name, self.reserve_generated_key(&mut cursor)?, expected)?;
        }
        let mut names = Vec::new();
        names
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::allocation_failed("Cannot allocate scope identifier storage"))?;
        for slot in bindings.values() {
            names.push(Node::new(Self::copy_mark_text(slot)?, ())?);
        }
        self.push_assigned_scope(bindings)?;
        for node in names {
            self.identifiers.publish(node);
        }
        self.fresh = cursor;
        Ok(())
    }
    /// 追加一个尚未填充的函数槽。函数表增长与槽本身的存储都要可失败，
    /// 失败时不改变函数表长度，调用方可在同一 VM 内重试。
    fn push_function_slot(&mut self) -> Result<usize> {
        self.expansion.cancellation.check()?;
        self.functions
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot grow compiler function table"))?;
        let id = self.functions.len();
        self.functions.push(Function::default());
        Ok(id)
    }
    /// 参数作用域与函数槽一起准备：作用域收集、槽名分配或函数表增长失败时，
    /// 函数表长度与作用域栈都回到调用前，原 VM 可重试。
    fn open_parameter_function(
        &mut self,
        mut params: Vec<String>,
        mut rest: Option<String>,
    ) -> Result<usize> {
        let mut scope = Vec::new();
        scope
            .try_reserve_exact(params.len() + usize::from(rest.is_some()))
            .map_err(|_| Error::allocation_failed("Cannot retain closure scope names"))?;
        for name in params.iter().chain(rest.iter()) {
            scope.push(crate::syntax::identifier_text(name)?);
        }
        // 生成的槽名按 JVM 兼容编译器的词法顺序排序。
        scope.sort_unstable();
        if scope.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(error("Duplicate lambda formal"));
        }
        let id = self.push_function_slot()?;
        let scopes = self.scopes.len();
        let result = self.push_scope(scope).and_then(|()| {
            for name in params.iter_mut().chain(rest.iter_mut()) {
                *name = crate::syntax::identifier_text(self.slot_ref(name))?;
            }
            Ok(())
        });
        if let Err(failure) = result {
            while self.scopes.len() > scopes {
                self.pop_scope();
            }
            self.functions.truncate(id);
            return Err(failure);
        }
        self.functions[id] = Function {
            trace_scope: TraceScope::Body,
            params,
            rest,
            ..Function::default()
        };
        Ok(id)
    }
    fn push_assigned_scope(&mut self, bindings: ScopeBindings<String>) -> Result<()> {
        self.expansion.reserve_frame(&mut self.scopes)?;
        self.expansion.reserve_frame(&mut self.record_scopes)?;
        self.expansion.reserve_frame(&mut self.macro_scopes)?;
        self.scopes.push(bindings);
        self.locals_function = None;
        self.record_scopes.push(RecordScope::default());
        self.macro_scopes.push(SyntaxScope {
            runtime: Some(self.scopes.len() - 1),
            bindings: SharedNames::default(),
            region: None,
        });
        if let Err(error) = self.ensure_binding_region() {
            self.pop_scope();
            return Err(error);
        }
        Ok(())
    }
    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.locals_function = None;
        self.record_scopes.pop();
        self.macro_scopes.pop();
    }
    fn record_binding(&self, name: &str) -> core::result::Result<&(String, String), &'static str> {
        for i in (0..self.record_scopes.len()).rev() {
            if i > 0 && self.scopes[i - 1].contains_key(name) {
                return Err("Record name is shadowed by a variable");
            }
            if let Some(binding) = self.record_scopes[i].get(name) {
                return Ok(binding);
            }
        }
        Err("Unknown syntactic record name")
    }
    fn record_reference<'a>(
        &'a self,
        datum: &'a Datum,
    ) -> core::result::Result<&'a (String, String), &'static str> {
        let name = datum.as_symbol().ok_or("Expected identifier")?;
        let reference = match datum {
            Datum::Identifier(id) => id.reference.as_deref(),
            _ => None,
        };
        let Some(reference) = reference else {
            return self.record_binding(name).or_else(|error| {
                if let Datum::Identifier(id) = datum {
                    if let IdentifierBinding::Syntax(canonical) = &id.binding {
                        return self.record_binding(canonical);
                    }
                }
                Err(error)
            });
        };
        for i in (0..self.record_scopes.len()).rev() {
            if i > 0
                && self.scopes[i - 1]
                    .get(name)
                    .is_some_and(|s| !reference.runtime.contains(s))
            {
                return Err("Record name is shadowed by a variable");
            }
            if let Some(binding) = self.record_scopes[i].get(name) {
                if !reference.records.contains(binding) {
                    return Ok(binding);
                }
            }
        }
        reference
            .context
            .records
            .get(name)
            .ok_or("Unknown retained record name")
    }
    fn contextual_name(&mut self, template: &Datum, name: &str) -> Result<String> {
        syntax_rules::copy_work::text(self, name)?;
        let Datum::Identifier(id) = template else {
            return Ok(name.into());
        };
        let Some((_, group)) = self.introductions.get(&id.key) else {
            return Ok(name.into());
        };
        for (key, (original, origin)) in self.introductions.iter() {
            syntax_rules::copy_work::charge(self, 0, 1 + name.len().min(original.len()) as u64)?;
            if original == name {
                syntax_rules::copy_work::charge(self, 0, 1 + group.len().min(origin.len()) as u64)?;
                if origin == group {
                    syntax_rules::copy_work::text(self, key)?;
                    return Ok(key.clone());
                }
            }
        }
        syntax_rules::copy_work::text(self, group)?;
        syntax_rules::copy_work::entry(self, name)?;
        let group = group.clone();
        let key = self.fresh_syntax_key()?;
        self.introductions.insert_owned(
            Self::copy_mark_text(&key)?,
            (Self::copy_mark_text(name)?, group),
        )?;
        Ok(key)
    }
    fn symbol_name(d: &Datum) -> Result<String> {
        if let Datum::Identifier(id) = d {
            Ok(id.name.clone())
        } else {
            symbol(d)
        }
    }
    fn record_form(&mut self, form: &Datum, condition: bool) -> Result<Vec<Datum>> {
        let xs = form.proper()?;
        let bad = |message: &str| Error::try_message(ErrorKind::Syntax, message);
        let args = &xs[1..];
        if args.is_empty() {
            return Err(bad("Missing record name"));
        }
        let (name, constructor, predicate) = if condition {
            if args.len() < 4 {
                return Err(bad("Invalid condition type definition"));
            }
            (symbol(&args[0])?, symbol(&args[2])?, symbol(&args[3])?)
        } else if args[0].as_symbol().is_some() {
            let name = symbol(&args[0])?;
            let text = Self::symbol_name(&args[0])?;
            (
                name.clone(),
                self.contextual_name(&args[0], &alloc::format!("make-{text}"))?,
                self.contextual_name(&args[0], &alloc::format!("{text}?"))?,
            )
        } else {
            let names = args[0].proper()?;
            if names.len() != 3 {
                return Err(bad("Invalid record naming specification"));
            }
            (symbol(&names[0])?, symbol(&names[1])?, symbol(&names[2])?)
        };
        if self.scopes.is_empty() && self.imports.as_ref().is_some_and(|i| i.contains_key(&name)) {
            return Err(error("Cannot redefine imported binding"));
        }
        let type_name = if args[0].as_symbol().is_some() {
            &args[0]
        } else {
            &args[0].proper()?[0]
        };
        let type_text = Self::symbol_name(type_name)?;
        let rtd = self.fresh_syntax_key()?;
        let rcd = self.fresh_syntax_key()?;
        let mut parent = Datum::Boolean(false, None);
        let mut parent_cd = Datum::Boolean(false, None);
        let mut protocol = Datum::Boolean(false, None);
        let mut uid = RuntimeDatum::Boolean(false);
        let mut sealed = Datum::Boolean(false, None);
        let mut opaque = Datum::Boolean(false, None);
        let mut fields = Vec::new();
        let mut accessors = Vec::new();
        // 记录声明只有七种子句。只保存标志，避免复制关键字或为集合分配节点。
        #[derive(Clone, Copy, PartialEq)]
        enum Clause {
            Fields,
            Parent,
            ParentRtd,
            Protocol,
            Sealed,
            Opaque,
            Nongenerative,
        }
        let mut seen = [false; 7];
        if condition {
            parent = Self::intrinsic(
                "%condition-type",
                vec![list(vec![
                    core_form("record-type-descriptor"),
                    args[1].try_copy(&self.expansion.cancellation)?,
                ])],
            );
            for field in &args[4..] {
                let parts = field.proper()?;
                if parts.len() != 2 {
                    return Err(bad("Invalid condition field"));
                }
                fields.push(RuntimeDatum::list(vec![
                    RuntimeDatum::symbol("immutable"),
                    RuntimeDatum::symbol(symbol(&parts[0])?),
                ]));
                accessors.push((symbol(&parts[1])?, None));
            }
        } else {
            for clause in &args[1..] {
                let parts = clause.proper()?;
                let key = match parts.first().and_then(|d| self.keyword_ref(d)) {
                    Some("fields") => Clause::Fields,
                    Some("parent") => Clause::Parent,
                    Some("parent-rtd") => Clause::ParentRtd,
                    Some("protocol") => Clause::Protocol,
                    Some("sealed") => Clause::Sealed,
                    Some("opaque") => Clause::Opaque,
                    Some("nongenerative") => Clause::Nongenerative,
                    Some(_) => {
                        self.remember_expansion_use(&parts[0])?;
                        return Err(bad("Unknown record clause"));
                    }
                    None => return Err(bad("Invalid record clause")),
                };
                self.remember_expansion_use(&parts[0])?;
                if core::mem::replace(&mut seen[key as usize], true) {
                    return Err(bad("Duplicate record clause"));
                }
                match key {
                    Clause::Fields => {
                        for field in &parts[1..] {
                            let (field, mutable, accessor, mutator) = if field.as_symbol().is_some()
                            {
                                let text = Self::symbol_name(field)?;
                                (
                                    text.clone(),
                                    false,
                                    self.contextual_name(
                                        type_name,
                                        &alloc::format!("{type_text}-{text}"),
                                    )?,
                                    None,
                                )
                            } else {
                                let spec = field.proper()?;
                                if spec.len() < 2 {
                                    return Err(bad("Invalid record field"));
                                }
                                let mutable = match self.keyword_ref(&spec[0]) {
                                    Some("mutable") => true,
                                    Some("immutable") => false,
                                    _ => return Err(bad("Unknown record field mutability")),
                                };
                                self.remember_expansion_use(&spec[0])?;
                                if !((mutable && (spec.len() == 2 || spec.len() == 4))
                                    || (!mutable && (spec.len() == 2 || spec.len() == 3)))
                                {
                                    return Err(bad("Invalid record field accessor names"));
                                }
                                let field = Self::symbol_name(&spec[1])?;
                                let accessor = if spec.len() > 2 {
                                    symbol(&spec[2])?
                                } else {
                                    self.contextual_name(
                                        type_name,
                                        &alloc::format!("{type_text}-{field}"),
                                    )?
                                };
                                let mutator = if mutable {
                                    Some(if spec.len() == 4 {
                                        symbol(&spec[3])?
                                    } else {
                                        self.contextual_name(
                                            type_name,
                                            &alloc::format!("{type_text}-{field}-set!"),
                                        )?
                                    })
                                } else {
                                    None
                                };
                                (field, mutable, accessor, mutator)
                            };
                            fields.push(RuntimeDatum::list(vec![
                                RuntimeDatum::symbol(if mutable { "mutable" } else { "immutable" }),
                                RuntimeDatum::symbol(field),
                            ]));
                            accessors.push((accessor, mutator));
                        }
                    }
                    Clause::Parent => {
                        if parts.len() != 2 || seen[Clause::ParentRtd as usize] {
                            return Err(bad("Invalid record parent clause"));
                        }
                        if parts[1].as_symbol() == Some(name.as_str())
                            && self.record_binding(&name).is_err()
                        {
                            return Err(bad("Record cannot be its own parent"));
                        }
                        parent = list(vec![
                            core_form("record-type-descriptor"),
                            parts[1].try_copy(&self.expansion.cancellation)?,
                        ]);
                        parent_cd = list(vec![
                            core_form("record-constructor-descriptor"),
                            parts[1].try_copy(&self.expansion.cancellation)?,
                        ]);
                    }
                    Clause::ParentRtd => {
                        if parts.len() != 3 || seen[Clause::Parent as usize] {
                            return Err(bad("Invalid parent-rtd clause"));
                        }
                        parent = parts[1].try_copy(&self.expansion.cancellation)?;
                        parent_cd = parts[2].try_copy(&self.expansion.cancellation)?;
                    }
                    Clause::Protocol => {
                        if parts.len() != 2 {
                            return Err(bad("Invalid protocol clause"));
                        }
                        protocol = parts[1].try_copy(&self.expansion.cancellation)?;
                    }
                    Clause::Sealed | Clause::Opaque => {
                        if parts.len() != 2 || !matches!(parts[1], Datum::Boolean(_, _)) {
                            return Err(bad("Expected literal boolean"));
                        }
                        if key == Clause::Sealed {
                            sealed = parts[1].try_copy(&self.expansion.cancellation)?;
                        } else {
                            opaque = parts[1].try_copy(&self.expansion.cancellation)?;
                        }
                    }
                    Clause::Nongenerative => {
                        if parts.len() > 2 {
                            return Err(bad("Invalid nongenerative clause"));
                        }
                        uid = RuntimeDatum::symbol(if parts.len() == 2 {
                            symbol(&parts[1])?
                        } else {
                            let declaration = self.fresh_syntax_key()?;
                            alloc::format!("\0record/{}/{declaration}", self.epoch)
                        });
                    }
                }
            }
        }
        if seen[Clause::Protocol as usize] {
            protocol = Self::intrinsic("%record-require-protocol", vec![protocol]);
        }
        let type_expression = Self::intrinsic(
            "make-record-type-descriptor",
            vec![
                Datum::Constant(RuntimeDatum::symbol(&type_text)),
                parent,
                Datum::Constant(uid),
                sealed,
                opaque,
                Datum::Constant(RuntimeDatum::Vector(fields)),
            ],
        );
        let constructor_expression = Self::intrinsic(
            "%make-syntactic-constructor-descriptor",
            vec![s(&rtd), parent_cd, protocol],
        );
        let setup = RecordSetup {
            source: self.datum_location(form),
            name,
            rtd: rtd.clone(),
            rcd: rcd.clone(),
            type_expression,
            constructor_expression,
            initializer_records: RecordScope::snapshot(&self.record_scopes)?,
        };
        let mut out = vec![
            Datum::RecordSetup(crate::syntax::share(setup)?),
            list(vec![
                core_form("define"),
                s(&constructor),
                Self::intrinsic("record-constructor", vec![s(&rcd)]),
            ]),
            list(vec![
                core_form("define"),
                s(&predicate),
                Self::intrinsic(
                    if condition {
                        "condition-predicate"
                    } else {
                        "record-predicate"
                    },
                    vec![s(&rtd)],
                ),
            ]),
        ];
        for (index, (accessor, mutator)) in accessors.into_iter().enumerate() {
            let index = Datum::Constant(RuntimeDatum::Number(crate::Number::integer(index as i64)));
            let getter = Self::intrinsic(
                "record-accessor",
                vec![s(&rtd), index.try_copy(&self.expansion.cancellation)?],
            );
            let getter = if condition {
                Self::intrinsic("condition-accessor", vec![s(&rtd), getter])
            } else {
                getter
            };
            out.push(list(vec![core_form("define"), s(&accessor), getter]));
            if let Some(mutator) = mutator {
                out.push(list(vec![
                    core_form("define"),
                    s(&mutator),
                    Self::intrinsic("record-mutator", vec![s(&rtd), index]),
                ]));
            }
        }
        Ok(out)
    }
    fn fresh_candidate(cursor: &mut usize) -> Result<String> {
        use core::fmt::Write;
        let digits = cursor.checked_ilog10().unwrap_or(0) as usize + 1;
        let mut key = String::new();
        key.try_reserve_exact("\0generated/".len() + digits)
            .map_err(|_| Error::allocation_failed("Generated identifier storage unavailable"))?;
        write!(&mut key, "\0generated/{}", *cursor)
            .expect("writing an integer into a preallocated String");
        *cursor += 1;
        Ok(key)
    }

    fn copy_mark_text(text: &str) -> Result<String> {
        let mut owned = String::new();
        owned
            .try_reserve_exact(text.len())
            .map_err(|_| Error::allocation_failed("Macro identifier copy unavailable"))?;
        owned.push_str(text);
        Ok(owned)
    }
    fn intrinsic(name: &'static str, args: Vec<Datum>) -> Datum {
        let mut call = vec![Datum::Builtin(name)];
        call.extend(args);
        list(call)
    }
    fn marker<'a>(&'a self, datum: &'a Datum) -> Option<&'a str> {
        self.keyword_ref(datum)
            .filter(|name| matches!(*name, "quasiquote" | "unquote" | "unquote-splicing"))
    }
    fn qq_cons(&mut self, car: Datum, cdr: Datum) -> Result<Datum> {
        if let (Datum::Constant(a), Datum::Constant(b)) = (&car, &cdr) {
            let cost = match b {
                RuntimeDatum::List(xs, _) => xs.len() + 1,
                _ => 1,
            };
            self.expansion_work = self.expansion_work.saturating_add(cost);
            if self.expansion_work > self.limits.syntax_nodes {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Quasiquote folding work limit exceeded",
                ));
            }
            syntax_rules::copy_work::charge(self, 0, cost as u64)?;
            let mut xs = vec![a.clone()];
            let tail = if let RuntimeDatum::List(more, tail) = b {
                xs.extend_from_slice(more);
                tail.clone()
            } else {
                Some(
                    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(b.clone()).map_err(
                        |_| Error::allocation_failed("Cannot allocate quasiquote list tail"),
                    )?,
                )
            };
            Ok(Datum::Constant(RuntimeDatum::List(xs, tail)))
        } else {
            Ok(Self::intrinsic("cons", vec![car, cdr]))
        }
    }
    fn qq(&mut self, datum: &Datum, level: usize, nesting: usize) -> Result<Datum> {
        if nesting > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Quasiquote nesting limit exceeded",
            ));
        }
        if let Datum::Vector(xs, _) = datum {
            let result = self.qq_sequence(xs, None, level, false, nesting + 1)?;
            return Ok(
                if let Datum::Constant(RuntimeDatum::List(xs, None)) = result {
                    Datum::Constant(RuntimeDatum::Vector(xs))
                } else {
                    Self::intrinsic("list->vector", vec![result])
                },
            );
        }
        let Datum::List(xs, tail, _) = datum else {
            if self.marker(datum).is_some() {
                return Err(error("Quasiquote marker requires parentheses"));
            }
            return Ok(Datum::Constant(datum.runtime()?));
        };
        if let Some(marker) = xs.first().and_then(|x| self.marker(x)) {
            if tail.is_some() || xs.len() != 2 {
                return Err(error("Malformed quasiquote marker"));
            }
            if marker != "quasiquote" && level == 1 {
                if marker == "unquote-splicing" {
                    return Err(error("Splicing requires sequence context"));
                }
                return xs[1].try_copy(&self.expansion.cancellation);
            }
            let retained = Datum::Constant(xs[0].runtime()?);
            let operands = if marker == "quasiquote" {
                let nested = self.qq(&xs[1], level + 1, nesting + 1)?;
                self.qq_cons(nested, Datum::Constant(RuntimeDatum::list(Vec::new())))?
            } else {
                self.qq_sequence(&xs[1..], None, level - 1, true, nesting + 1)?
            };
            return self.qq_cons(retained, operands);
        }
        self.qq_sequence(xs, tail.as_deref(), level, true, nesting + 1)
    }
    fn qq_sequence(
        &mut self,
        xs: &[Datum],
        tail: Option<&Datum>,
        level: usize,
        is_list: bool,
        nesting: usize,
    ) -> Result<Datum> {
        if nesting > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Quasiquote nesting limit exceeded",
            ));
        }
        let mut result = if let Some(t) = tail {
            self.qq(t, level, nesting + 1)?
        } else {
            Datum::Constant(RuntimeDatum::list(Vec::new()))
        };
        let mut count = xs.len();
        if is_list {
            for i in 1..xs.len() {
                if self.marker(&xs[i]).is_some() {
                    let mut rest = Vec::new();
                    syntax_rules::copy_work::reserve_slots(self, &mut rest, xs.len() - i)?;
                    for item in &xs[i..] {
                        rest.push(item.try_copy(&self.expansion.cancellation)?);
                    }
                    let dotted = match tail {
                        Some(tail) => Some(crate::syntax::syntax_box(
                            tail.try_copy(&self.expansion.cancellation)?,
                        )?),
                        None => None,
                    };
                    result = self.qq(&Datum::List(rest, dotted, None), level, nesting + 1)?;
                    count = i;
                    break;
                }
            }
        }
        for item in xs[..count].iter().rev() {
            if let Datum::List(parts, dotted, _) = item {
                if let Some(marker) = parts
                    .first()
                    .and_then(|x| self.marker(x))
                    .filter(|m| *m != "quasiquote")
                {
                    if dotted.is_some() {
                        return Err(error("Malformed quasiquote marker"));
                    }
                    if level == 1 {
                        for part in parts[1..].iter().rev() {
                            result = Self::intrinsic(
                                if marker == "unquote" {
                                    "cons"
                                } else {
                                    "append"
                                },
                                vec![part.try_copy(&self.expansion.cancellation)?, result],
                            );
                        }
                    } else {
                        let operands =
                            self.qq_sequence(&parts[1..], None, level - 1, true, nesting + 1)?;
                        let nested =
                            self.qq_cons(Datum::Constant(parts[0].runtime()?), operands)?;
                        result = self.qq_cons(nested, result)?;
                    }
                    continue;
                }
            }
            let item = self.qq(item, level, nesting + 1)?;
            result = self.qq_cons(item, result)?;
        }
        Ok(result)
    }
    fn share_value_groups(
        &self,
        groups: Vec<ValueBindingGroup>,
    ) -> Result<triomphe::Arc<Vec<ValueBindingGroup>>> {
        if let Some(budget) = &self.expansion.budget {
            let header =
                core::mem::size_of::<Vec<ValueBindingGroup>>() + 2 * core::mem::size_of::<usize>();
            budget.allocate(header as u64)?;
        }
        triomphe::Arc::try_new(groups)
            .map_err(|_| Error::allocation_failed("Cannot share value binding groups"))
    }

    fn register_visible_locals(&mut self, f: usize) -> Result<()> {
        if self.locals_function == Some(f) {
            return Ok(());
        }
        let locals = &mut self.functions[f].locals;
        for scope in &self.scopes {
            for (i, (name, slot)) in scope.iter().enumerate() {
                if i % 64 == 0 {
                    self.expansion.cancellation.check()?;
                }
                if locals.get(slot) != Some(name) {
                    locals.try_set(
                        crate::syntax::identifier_text(slot)?,
                        crate::syntax::identifier_text(name)?,
                        "Cannot record compiled local name",
                    )?;
                }
            }
        }
        self.locals_function = Some(f);
        Ok(())
    }

    fn emit(&mut self, f: usize, op: Op) -> Result<usize> {
        self.expansion.cancellation.check()?;
        if let Some(budget) = &self.expansion.budget {
            budget.work(1)?;
            if self.functions[f].code.is_empty() {
                budget.allocate(
                    (core::mem::size_of::<Vec<Op>>() + 2 * core::mem::size_of::<usize>()) as u64,
                )?;
            }
            budget.allocate(
                (core::mem::size_of::<Op>() + core::mem::size_of::<Option<crate::SourceSpan>>())
                    as u64,
            )?;
        }
        if self.count >= self.limits.code_instructions {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Bytecode instruction limit exceeded",
            ));
        }
        self.register_visible_locals(f)?;
        let function = &mut self.functions[f];
        let at = function.code.len();
        let lexical_depth = match &op {
            Op::Load(slot) | Op::Set(slot) => function.locals.get(slot).and_then(|name| {
                self.scopes
                    .iter()
                    .rev()
                    .position(|scope| scope.get(name) == Some(slot))
            }),
            _ => None,
        };
        // 指令、源码位置与词法深度必须同步增长。三项都在顺序号提交前预留，
        // 任一项被拒绝时该次 emit 不留下半条指令。
        function
            .code
            .try_reserve_push(1, &self.expansion.cancellation)?;
        function
            .locations
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot grow compiled source locations"))?;
        function
            .lexical_depths
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot grow compiled lexical depths"))?;
        self.count += 1;
        function.code.push_reserved(op);
        function.locations.push(self.location.clone());
        function.lexical_depths.push(lexical_depth);
        Ok(at)
    }
    fn patch(&mut self, f: usize, at: usize, target: usize) -> Result<()> {
        match &mut self.functions[f]
            .code
            .try_as_mut_slice(&self.expansion.cancellation)?[at]
        {
            Op::Jump(n) | Op::JumpFalse(n) => *n = target,
            _ => unreachable!(),
        }
        Ok(())
    }
    fn keyword_ref<'a>(&'a self, d: &'a Datum) -> Option<&'a str> {
        if let Datum::Core(core) = d {
            return Some(core);
        }
        if matches!(d, Datum::Identifier(_)) {
            return match self.identifier_binding_ref(d) {
                ResolvedBinding::Syntax(name) => Some(name),
                _ => None,
            };
        }
        let name = d.as_symbol()?;
        if self
            .scopes
            .iter()
            .rev()
            .any(|scope| scope.contains_key(name))
        {
            None
        } else {
            if self.globals.contains_key(name) {
                return None;
            }
            if name == "import" {
                return Some(name);
            }
            match &self.imports {
                None if self.realm.library_set.syntax_enabled(name) => Some(name),
                None => None,
                Some(imports) => imports
                    .get(name)
                    .filter(|binding| binding.syntax)
                    .map(|binding| binding.canonical.as_str()),
            }
        }
    }
    fn identifier_binding(&self, d: &Datum) -> Result<IdentifierBinding> {
        crate::syntax::copy_binding(self.identifier_binding_ref(d))
    }
    fn identifier_binding_ref<'a>(&'a self, d: &'a Datum) -> ResolvedBinding<&'a str> {
        if let Datum::Core(name) = d {
            return ResolvedBinding::Syntax(name);
        }
        let Some(name) = d.as_symbol() else {
            return ResolvedBinding::Unbound("");
        };
        let identifier = if let Datum::Identifier(id) = d {
            Some(id.as_ref())
        } else {
            None
        };
        self.scoped_binding_ref(name, identifier)
    }
    fn scoped_binding_ref<'a>(
        &'a self,
        name: &'a str,
        identifier: Option<&'a Identifier>,
    ) -> ResolvedBinding<&'a str> {
        let reference = identifier.and_then(|id| id.reference.as_deref());
        for scope in self.macro_scopes.iter().rev() {
            if let Some(index) = scope.runtime {
                if let Some(slot) = self.scopes[index].get(name) {
                    if !reference.is_some_and(|r| r.runtime.contains(slot)) {
                        return ResolvedBinding::Runtime(slot);
                    }
                }
            }
            if let Some(id) = scope.bindings.get(name) {
                if !reference.is_some_and(|r| r.macros.contains(id)) {
                    return ResolvedBinding::Macro(*id);
                }
            }
        }
        if let Some(id) = identifier {
            if self.globals.contains_key(&id.key) {
                return ResolvedBinding::Runtime(self.slot_ref(&id.key));
            }
            return self
                .realm
                .resolve_identifier_ref(id)
                .map_name(String::as_str);
        }
        if self.globals.contains_key(name) {
            return ResolvedBinding::Runtime(self.slot_ref(name));
        }
        if let Some(imports) = &self.imports {
            return imports.get(name).map_or(
                ResolvedBinding::Unbound(name),
                crate::libraries::Binding::resolved,
            );
        }
        if !self.realm.library_set.syntax_enabled(name) {
            return ResolvedBinding::Unbound(name);
        }
        if crate::standard_libraries::STANDARD
            .iter()
            .any(|(_, _, names)| names.contains(&name))
        {
            return ResolvedBinding::Syntax(name);
        }
        if crate::primitives::NAMES.contains(&name)
            || crate::stdlib::EXPORTS.contains(&name)
            || crate::records::NAMES.contains(&name)
            || crate::bytevectors::NAMES.contains(&name)
            || crate::syntax::NAMES.contains(&name)
            || crate::conditions::names().any(|n| n == name)
        {
            ResolvedBinding::Runtime(name)
        } else {
            ResolvedBinding::Unbound(name)
        }
    }
    fn macro_id(&self, d: &Datum) -> Option<usize> {
        if let ResolvedBinding::Macro(id) = self.identifier_binding_ref(d) {
            Some(id)
        } else {
            None
        }
    }
    fn define_macro(&mut self, name: String, source: &Datum) -> Result<()> {
        if self.scopes.is_empty()
            && self
                .imports
                .as_ref()
                .is_some_and(|imports| imports.contains_key(&name))
        {
            return Err(error("Cannot redefine imported binding"));
        }
        let id = self.reserve_macro(name)?;
        let transformer = syntax_rules::Transformer::parse(self, source)?;
        self.macros.prepare_write(0, self.expansion)?[id] = Some(transformer);
        Ok(())
    }
    fn reserve_macro(&mut self, name: String) -> Result<usize> {
        if let Some(id) = self.macro_scopes.last().unwrap().bindings.get(&name) {
            if self.macros[*id].is_none() {
                return Ok(*id);
            }
        }
        let id = self.macros.len();
        self.macros.prepare_write(1, self.expansion)?.push(None);
        self.macro_scopes.last_mut().unwrap().bindings.set(
            &name,
            id,
            &self.expansion.cancellation,
        )?;
        self.remember_region_binding(&name, IdentifierBinding::Macro(id), false)?;
        Ok(id)
    }
    fn expand_head(&mut self, datum: &Datum) -> Result<Option<Datum>> {
        let mut expanded = None;
        loop {
            let input = expanded.as_ref().unwrap_or(datum);
            let id = match input {
                Datum::List(xs, _, _)
                    if xs.first().and_then(|d| self.keyword_ref(d)) == Some("set!") =>
                {
                    if xs.len() != 3 {
                        return Err(error("set! requires identifier and value"));
                    }
                    xs.get(1).and_then(|d| self.macro_id(d))
                }
                Datum::List(xs, _, _) => xs.first().and_then(|d| self.macro_id(d)),
                _ => self.macro_id(input),
            };
            let Some(id) = id else {
                break;
            };
            let used = match input {
                Datum::List(xs, _, _)
                    if xs.first().and_then(|d| self.keyword_ref(d)) == Some("set!") =>
                {
                    &xs[1]
                }
                Datum::List(xs, _, _) => &xs[0],
                _ => input,
            };
            self.remember_expansion_use(used)?;
            if self.macro_expansions >= 4096 {
                let mut error =
                    Error::try_message(ErrorKind::Restriction, "Macro expansion limit exceeded");
                if let Some(span) = input.source().or(self.location.as_ref()) {
                    error.set_diagnostic_span(span.clone());
                }
                return Err(error);
            }
            self.macro_expansions += 1;
            self.expansion_tick()?;
            let transformer = self.macros[id].clone().ok_or_else(|| {
                Error::try_message(ErrorKind::Syntax, "Transformer used before initialization")
            })?;
            let invocation = self.datum_location(input);
            if crate::runtime_costs::consume_source_expansion_arc_failure() {
                return Err(Error::allocation_failed("Cannot retain source expansion"));
            }
            let event = triomphe::Arc::try_new(crate::SourceExpansion {
                keyword: used_name(input).into(),
                invocation: invocation.clone().unwrap_or_else(|| {
                    crate::SourceSpan::synthetic_static("<generated>", 0, 0, 1, 1)
                }),
                definition: transformer.source.clone().unwrap_or_else(|| {
                    crate::SourceSpan::synthetic_static("<generated>", 0, 0, 1, 1)
                }),
            })
            .map_err(|_| Error::allocation_failed("Cannot retain source expansion"))?;
            let mut result = transformer.expand(self, input).map_err(|mut failure| {
                if failure.diagnostic_allocation_failed {
                    return failure;
                }
                let span = failure
                    .span
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(|| event.invocation.clone());
                // The expansion error is also exposed as the diagnostic cause.  Do not use
                // `Arc::new(failure.clone())` here: cloning the suppressed diagnostics and
                // allocating the shared cause must remain recoverable when the allocator is
                // already refusing requests.
                if let Some(cause) = failure.try_diagnostic_copy() {
                    failure.set_owned_cause(cause);
                } else {
                    failure.diagnostic_allocation_failed = true;
                }
                match span.expanded(event.clone()) {
                    Ok(span) => failure.set_diagnostic_span(span),
                    Err(_) => failure.diagnostic_allocation_failed = true,
                }
                failure
            })?;
            if let Some(collector) = self.expansion.inspector.clone() {
                collector.expanded(
                    self,
                    used_name(input),
                    input,
                    &result,
                    invocation,
                    transformer.source.clone(),
                )?;
            }
            self.attach_expansion(&mut result, &event, &mut 0, 0)?;
            expanded = Some(result);
        }
        Ok(expanded)
    }
    fn datum_location(&self, datum: &Datum) -> Option<crate::SourceSpan> {
        datum.source().cloned().or_else(|| self.location.clone())
    }
    fn attach_expansion(
        &mut self,
        datum: &mut Datum,
        event: &triomphe::Arc<crate::SourceExpansion>,
        work: &mut usize,
        depth: usize,
    ) -> Result<()> {
        self.expansion.cancellation.check()?;
        *work += 1;
        if *work > 100_000 || depth > 256 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Expansion source structure limit exceeded",
            )
            .with_span(event.invocation.clone()));
        }
        if let Some(budget) = &self.expansion.budget {
            budget.reserve(80, 0, 0, 1)?;
        }
        let span = datum
            .source()
            .cloned()
            .unwrap_or_else(|| event.invocation.clone())
            .expanded(event.clone())?;
        match datum {
            Datum::List(items, tail, source) => {
                *source = Some(span);
                for item in items {
                    self.attach_expansion(item, event, work, depth + 1)?;
                }
                if let Some(tail) = tail {
                    self.attach_expansion(tail, event, work, depth + 1)?;
                }
            }
            Datum::Vector(items, source) => {
                *source = Some(span);
                for item in items {
                    self.attach_expansion(item, event, work, depth + 1)?;
                }
            }
            Datum::Symbol(_, source) | Datum::Boolean(_, source) | Datum::Literal(_, source) => {
                *source = Some(span)
            }
            Datum::Identifier(id) => id.source = Some(span),
            _ => {}
        }
        Ok(())
    }
    fn reference(&self, name: &str) -> Result<Op> {
        if let Some(slot) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            return Ok(Op::Load(Self::copy_mark_text(slot)?));
        }
        if self.globals.contains_key(name) {
            return Ok(Op::Load(Self::copy_mark_text(self.slot_ref(name))?));
        }
        match &self.imports {
            None => Ok(Op::Load(Self::copy_mark_text(name)?)),
            Some(imports) => {
                let binding = imports.get(name).ok_or_else(|| {
                    Error::try_formatted_message(
                        ErrorKind::Compile,
                        format_args!("Unbound identifier: {name}"),
                    )
                })?;
                if binding.syntax && !binding.canonical.starts_with('&') {
                    return Err(error("Identifier is unavailable as a runtime value"));
                }
                Ok(
                    if let Some(index) = binding
                        .canonical
                        .strip_prefix("\0native:")
                        .and_then(|n| n.parse().ok())
                    {
                        Op::NativeHost(index)
                    } else if binding.canonical.starts_with('\0') {
                        Op::Load(Self::copy_mark_text(&binding.canonical)?)
                    } else {
                        Op::Standard(Self::copy_mark_text(&binding.canonical)?)
                    },
                )
            }
        }
    }
    fn install_local_syntax(
        &mut self,
        args: &[Datum],
        recursive: bool,
    ) -> Result<BTreeSet<String>> {
        if args.is_empty() {
            return Err(error("Local syntax requires bindings"));
        }
        let bindings = args[0].proper()?;
        if bindings.len() > 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Syntax binding count limit exceeded",
            ));
        }
        let mut names = BTreeSet::new();
        let mut parsed = Vec::new();
        for binding in bindings {
            let pair = binding.proper()?;
            if pair.len() != 2 {
                return Err(error("Invalid local syntax binding"));
            }
            let name = symbol(&pair[0])?;
            if !names.insert(name.clone()) {
                return Err(error("Duplicate local syntax name"));
            }
            if recursive {
                let id = self.macros.len();
                self.macros.prepare_write(1, self.expansion)?.push(None);
                self.macro_scopes.last_mut().unwrap().bindings.set(
                    &name,
                    id,
                    &self.expansion.cancellation,
                )?;
                self.remember_region_binding(&name, IdentifierBinding::Macro(id), false)?;
            }
            parsed.push((name, &pair[1]));
        }
        let mut transformers = Vec::new();
        let local_region = if recursive {
            None
        } else {
            self.macro_scopes.last_mut().unwrap().region.take()
        };
        for (name, source) in parsed {
            let transformer = syntax_rules::Transformer::parse(self, source)?;
            if recursive {
                let id = *self
                    .macro_scopes
                    .last()
                    .unwrap()
                    .bindings
                    .get(&name)
                    .expect("reserved recursive syntax binding");
                self.macros.prepare_write(0, self.expansion)?[id] = Some(transformer);
            } else {
                transformers.push((name, transformer));
            }
        }
        if !recursive {
            self.macro_scopes.last_mut().unwrap().region = local_region;
            for (name, transformer) in transformers {
                let id = self.macros.len();
                self.macros
                    .prepare_write(1, self.expansion)?
                    .push(Some(transformer));
                self.macro_scopes.last_mut().unwrap().bindings.set(
                    &name,
                    id,
                    &self.expansion.cancellation,
                )?;
                self.remember_region_binding(&name, IdentifierBinding::Macro(id), false)?;
            }
        }
        Ok(names)
    }
    fn local_syntax(
        &mut self,
        f: usize,
        args: &[Datum],
        recursive: bool,
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("Local syntax expression requires a body"));
        }
        self.with_syntax_scope(|c| {
            c.install_local_syntax(args, recursive)?;
            c.compile_begin(f, &args[1..], tail, depth)
        })?;
        Ok(())
    }
    fn with_syntax_scope<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<(T, SyntaxScope)> {
        self.expansion.reserve_frame(&mut self.macro_scopes)?;
        self.macro_scopes.push(SyntaxScope::default());
        let result = self.ensure_binding_region().and_then(|()| body(self));
        let scope = self.macro_scopes.pop().unwrap();
        result.map(|value| (value, scope))
    }
    fn try_slot(&self, name: &str) -> Result<String> {
        crate::syntax::identifier_text(self.slot_ref(name))
    }
    fn slot(&self, name: &str) -> String {
        self.slot_ref(name).into()
    }
    fn slot_ref<'a>(&'a self, name: &'a str) -> &'a str {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .or_else(|| self.global_slots.get(name))
            .map_or(name, String::as_str)
    }
    fn body(&mut self, f: usize, forms: &[Datum], local: bool) -> Result<()> {
        if local {
            self.push_scope(BTreeSet::new())?;
        }
        let result = self.body_region(f, forms, local);
        if local {
            self.pop_scope();
        }
        result
    }
    fn body_region(&mut self, f: usize, forms: &[Datum], local: bool) -> Result<()> {
        let mut staged = self.prepare_body(f, forms, local)?;
        let saved = core::mem::take(&mut self.macro_scopes);
        let result = self.compile_body_forms(f, forms, &mut staged, &saved);
        self.macro_scopes = saved;
        result
    }
    async fn body_region_sliced(
        &mut self,
        f: usize,
        forms: &[Datum],
        local: bool,
        steps: core::num::NonZeroUsize,
    ) -> Result<()> {
        let mut staged = self.prepare_body_sliced(f, forms, local, steps).await?;
        let saved = core::mem::take(&mut self.macro_scopes);
        let result = self
            .compile_body_forms_sliced(f, forms, &mut staged, &saved, steps)
            .await;
        self.macro_scopes = saved;
        result
    }
    fn prepare_body(
        &mut self,
        f: usize,
        forms: &[Datum],
        local: bool,
    ) -> Result<Vec<(StagedForm, Vec<SyntaxScope>)>> {
        let mut body = self.begin_body_expansion(local)?;
        let result = self.expand_body(forms, &mut body, 0, Some(0));
        self.finish_body_expansion(f, body, result)
    }
    async fn prepare_body_sliced(
        &mut self,
        f: usize,
        forms: &[Datum],
        local: bool,
        steps: core::num::NonZeroUsize,
    ) -> Result<Vec<(StagedForm, Vec<SyntaxScope>)>> {
        let mut body = self.begin_body_expansion(local)?;
        let result = self
            .expand_body_sliced(forms, &mut body, 0, Some(0), steps)
            .await;
        self.finish_body_expansion(f, body, result)
    }
    fn begin_body_expansion(&mut self, local: bool) -> Result<BodyExpansion> {
        self.ensure_binding_region()?;
        let region_depth = self.macro_scopes.len();
        let body = BodyExpansion {
            scope_depth: region_depth,
            forms: Vec::new(),
            declared: crate::name_table::NameTable::new(),
            definitions: crate::name_table::NameTable::new(),
            syntax_definitions: crate::name_table::NameTable::new(),
            expression: false,
            local,
        };
        self.expansion.reserve_frame(&mut self.binding_uses)?;
        self.binding_uses.push(ExpansionUses {
            runtime_depth: self.scopes.len(),
            macro_depth: self.macro_scopes.len(),
            names: crate::name_table::NameTable::new(),
        });
        Ok(body)
    }
    fn finish_body_expansion(
        &mut self,
        f: usize,
        body: BodyExpansion,
        expanded: Result<()>,
    ) -> Result<Vec<(StagedForm, Vec<SyntaxScope>)>> {
        self.binding_uses.pop();
        expanded?;
        if body.local && !body.expression {
            return Err(error("Body requires final expression"));
        }
        if body.forms.is_empty() {
            self.emit(f, Op::Constant(RuntimeDatum::Unspecified))?;
            return Ok(body.forms);
        }
        if body.local || !self.interactive || self.namespace.is_some() {
            for name in body.definitions.keys() {
                self.emit(f, Op::Declare(self.try_slot(name)?))?;
            }
        }
        Ok(body.forms)
    }
    fn compile_body_forms(
        &mut self,
        f: usize,
        input: &[Datum],
        forms: &mut [(StagedForm, Vec<SyntaxScope>)],
        saved: &[SyntaxScope],
    ) -> Result<()> {
        let n = forms.len();
        for (i, (form, inner)) in forms.iter_mut().enumerate() {
            self.compile_staged_form(f, input, form, inner, saved, i + 1 == n)?;
        }
        Ok(())
    }
    async fn compile_body_forms_sliced(
        &mut self,
        f: usize,
        input: &[Datum],
        forms: &mut [(StagedForm, Vec<SyntaxScope>)],
        saved: &[SyntaxScope],
        steps: core::num::NonZeroUsize,
    ) -> Result<()> {
        let n = forms.len();
        for (i, (form, inner)) in forms.iter_mut().enumerate() {
            if i != 0 && i % steps.get() == 0 {
                yield_to_host().await;
                self.expansion.cancellation.check()?;
            }
            self.compile_staged_form(f, input, form, inner, saved, i + 1 == n)?;
        }
        Ok(())
    }
    fn compile_staged_form(
        &mut self,
        f: usize,
        input: &[Datum],
        form: &StagedForm,
        inner: &mut Vec<SyntaxScope>,
        saved: &[SyntaxScope],
        last: bool,
    ) -> Result<()> {
        let mut scope = self.copy_syntax_scopes(saved, inner.len())?;
        scope.append(inner);
        self.macro_scopes = scope;
        let form = match form {
            StagedForm::Input(index) => &input[*index],
            StagedForm::Expanded(form) => form,
        };
        self.expr_with_definition(f, form, last, 0, true)?;
        if !last {
            self.emit(f, Op::Pop)?;
        }
        Ok(())
    }
    fn copy_syntax_scopes(
        &self,
        scopes: &[SyntaxScope],
        additional: usize,
    ) -> Result<Vec<SyntaxScope>> {
        let mut result = Vec::new();
        syntax_rules::copy_work::reserve_slots(
            self,
            &mut result,
            scopes.len().saturating_add(additional),
        )?;
        for scope in scopes {
            for name in scope.bindings.keys() {
                syntax_rules::copy_work::entry(self, name)?;
            }
            result.push(scope.clone());
        }
        Ok(result)
    }
    fn reserve_name(&mut self, name: String, body: &mut BodyExpansion) -> Result<()> {
        let declared = body.declared.try_set(
            crate::syntax::identifier_text(&name)?,
            (),
            "Cannot record declared body name",
        )?;
        if declared.is_some() {
            return Ok(());
        }
        self.check_expansion_binding_change(&name)?;
        if body.local {
            if self.scopes.last().unwrap().contains_key(&name) {
                return Err(error("Duplicate internal binding"));
            }
            let slot = self.fresh_syntax_key()?;
            self.scopes
                .last_mut()
                .unwrap()
                .insert(crate::syntax::identifier_text(&name)?, slot)?;
            self.locals_function = None;
        } else {
            if self
                .imports
                .as_ref()
                .is_some_and(|imports| imports.contains_key(&name))
            {
                return Err(error("Cannot redefine imported binding"));
            }
            if let Some(namespace) = &self.namespace {
                self.global_slots
                    .insert(name.clone(), alloc::format!("{namespace}{name}"));
            }
            self.globals.set(&name, (), &self.expansion.cancellation)?;
        }
        self.remember_region_binding(
            &name,
            IdentifierBinding::Runtime(self.try_slot(&name)?),
            true,
        )?;
        Ok(())
    }
    fn expand_body(
        &mut self,
        forms: &[Datum],
        body: &mut BodyExpansion,
        nesting: usize,
        input_start: Option<usize>,
    ) -> Result<()> {
        let mut pending = single_item(
            (forms, nesting, input_start),
            "Cannot allocate body expansion stack",
        )?;
        self.advance_body(&mut pending, body, usize::MAX)
    }
    async fn expand_body_sliced(
        &mut self,
        forms: &[Datum],
        body: &mut BodyExpansion,
        nesting: usize,
        input_start: Option<usize>,
        steps: core::num::NonZeroUsize,
    ) -> Result<()> {
        let mut pending = single_item(
            (forms, nesting, input_start),
            "Cannot allocate body expansion stack",
        )?;
        loop {
            self.advance_body(&mut pending, body, steps.get())?;
            if pending.is_empty() {
                return Ok(());
            }
            yield_to_host().await;
            self.expansion.cancellation.check()?;
        }
    }
    // begin 拼接与先前的同步路径共用借用栈。递归语法处理直接进入普通函数。
    fn advance_body(
        &mut self,
        pending: &mut Vec<(&[Datum], usize, Option<usize>)>,
        body: &mut BodyExpansion,
        mut remaining: usize,
    ) -> Result<()> {
        while let Some((forms, nesting, input_start)) = pending.pop() {
            if nesting > self.limits.syntax_depth {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Body expansion nesting limit exceeded",
                ));
            }
            for (index, form) in forms.iter().enumerate() {
                if remaining == 0 {
                    pending.push((
                        &forms[index..],
                        nesting,
                        input_start.map(|offset| offset + index),
                    ));
                    return Ok(());
                }
                remaining -= 1;
                let begin = match form {
                    Datum::List(items, None, _) => items
                        .first()
                        .is_some_and(|head| self.keyword_ref(head) == Some("begin")),
                    _ => false,
                };
                if begin {
                    self.expansion_tick()?;
                    let items = form.proper()?;
                    self.remember_expansion_use(&items[0])?;
                    if items.len() == 1 && body.expression && body.local {
                        return Err(error("Empty begin in expression context"));
                    }
                    if let Some(budget) = &self.expansion.budget {
                        budget.allocate(
                            (2 * core::mem::size_of::<(&[Datum], usize, Option<usize>)>()) as u64,
                        )?;
                    }
                    pending.try_reserve(2).map_err(|_| {
                        Error::allocation_failed("Cannot grow body expansion stack")
                    })?;
                    pending.push((
                        &forms[index + 1..],
                        nesting,
                        input_start.map(|start| start + index + 1),
                    ));
                    pending.push((&items[1..], nesting + 1, None));
                    break;
                }
                self.expand_body_forms(
                    core::slice::from_ref(form),
                    body,
                    nesting,
                    input_start.map(|start| start + index),
                )?;
            }
        }
        Ok(())
    }
    // 递归展开普通表单时无需为枚举表和语法副本保留栈空间。
    #[inline(never)]
    fn enumeration_definition(&mut self, form: &Datum, body: &mut BodyExpansion) -> Result<Datum> {
        let xs = form.proper()?;
        if xs.len() != 4 {
            return Err(error(
                "define-enumeration requires name, members and constructor",
            ));
        }
        let name = symbol(&xs[1])?;
        let constructor = symbol(&xs[3])?;
        if name == constructor {
            return Err(error("Duplicate enumeration syntax name"));
        }
        let members = xs[2].proper()?;
        // 先校验形状，保留错误顺序。宏引入的成员按原始名称去重。
        for member in members {
            if member.as_symbol().is_none() {
                return Err(error("Expected identifier"));
            }
        }
        let mut seen = crate::name_table::NameTable::new();
        let mut unique = Vec::new();
        syntax_rules::copy_work::reserve_slots(self, &mut unique, members.len())?;
        for member in members {
            let name = match member {
                Datum::Identifier(id) => crate::syntax::identifier_text(&id.name)?,
                _ => symbol(member)?,
            };
            syntax_rules::copy_work::charge(
                self,
                (name.len() as u64).saturating_add(32),
                name.len() as u64,
            )?;
            let duplicate = seen
                .try_set(
                    crate::syntax::identifier_text(&name)?,
                    (),
                    "Cannot record enumeration member",
                )?
                .is_some();
            if !duplicate {
                unique.push(name);
            }
        }
        let names = unique;
        let runtime = self.fresh_syntax_key()?;
        self.reserve_name(crate::syntax::identifier_text(&runtime)?, body)?;
        for (name, slot) in [(name, None), (constructor, Some(self.try_slot(&runtime)?))] {
            self.check_expansion_binding_change(&name)?;
            if body.declared.contains_key(&name) {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Duplicate enumeration binding",
                ));
            }
            if body
                .syntax_definitions
                .try_set(
                    crate::syntax::identifier_text(&name)?,
                    (),
                    "Cannot record enumeration binding",
                )?
                .is_some()
            {
                return Err(Error::try_message(
                    ErrorKind::Syntax,
                    "Duplicate enumeration binding",
                ));
            }
            if self
                .imports
                .as_ref()
                .is_some_and(|imports| imports.contains_key(&name))
            {
                return Err(error("Cannot redefine imported binding"));
            }
            let id = self.macros.len();
            let mut copy = Vec::new();
            copy.try_reserve_exact(names.len())
                .map_err(|_| Error::allocation_failed("Cannot copy enumeration member names"))?;
            for member in &names {
                self.expansion.cancellation.check()?;
                copy.push(crate::syntax::identifier_text(member)?);
            }
            let mut transformer = syntax_rules::Transformer::enumeration(copy, slot)?;
            transformer.source = form.source().cloned();
            self.macros
                .prepare_write(1, self.expansion)?
                .push(Some(transformer.into_shared()?));
            self.macro_scopes.last_mut().unwrap().bindings.set(
                &name,
                id,
                &self.expansion.cancellation,
            )?;
            self.remember_region_binding(&name, IdentifierBinding::Macro(id), false)?;
        }
        let mut symbols = Vec::new();
        symbols
            .try_reserve_exact(names.len())
            .map_err(|_| Error::allocation_failed("Cannot allocate enumeration symbols"))?;
        for name in names {
            self.expansion.cancellation.check()?;
            symbols.push(RuntimeDatum::Symbol(name));
        }
        let mut call = Vec::new();
        call.try_reserve_exact(2)
            .map_err(|_| Error::allocation_failed("Cannot allocate enumeration call"))?;
        call.push(Datum::Builtin("make-enumeration"));
        call.push(Datum::Constant(RuntimeDatum::list(symbols)));
        let mut define = Vec::new();
        define
            .try_reserve_exact(3)
            .map_err(|_| Error::allocation_failed("Cannot allocate enumeration definition"))?;
        define.push(core_form("define"));
        define.push(Datum::Symbol(runtime, None));
        define.push(list(call));
        Ok(list(define))
    }

    #[inline(never)]
    fn push_pattern_scope(&mut self, body: &syntax_case::Body) -> Result<()> {
        let mut bindings = crate::name_table::NameTable::new();
        for (name, dimension) in &body.variables {
            self.expansion.cancellation.check()?;
            bindings.try_set(
                crate::syntax::identifier_text(name)?,
                (self.try_slot(name)?, *dimension),
                "Cannot allocate pattern binding",
            )?;
        }
        self.pattern_scopes
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot allocate pattern scope"))?;
        self.pattern_scopes.push(bindings);
        Ok(())
    }

    fn expand_body_forms(
        &mut self,
        forms: &[Datum],
        body: &mut BodyExpansion,
        nesting: usize,
        input_start: Option<usize>,
    ) -> Result<()> {
        if nesting > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Body expansion nesting limit exceeded",
            ));
        }
        for (index, form) in forms.iter().enumerate() {
            self.expansion_tick()?;
            if let Some(expanded) = self.expand_head(form)? {
                self.expand_body(&[expanded], body, nesting + 1, None)?;
                continue;
            }
            let kind = if let Datum::List(xs, None, _) = form {
                xs.first()
                    .and_then(|x| self.keyword_ref(x))
                    .map(Self::copy_mark_text)
                    .transpose()?
            } else {
                None
            };
            if matches!(
                kind.as_deref(),
                Some(
                    "begin"
                        | "let-syntax"
                        | "letrec-syntax"
                        | "define"
                        | "define-syntax"
                        | "define-record-type"
                        | "define-condition-type"
                        | "define-enumeration"
                )
            ) {
                self.remember_expansion_use(&form.proper()?[0])?;
            }
            match kind.as_deref() {
                Some("begin") => {
                    let xs = form.proper()?;
                    if xs.len() == 1 && body.expression && body.local {
                        return Err(error("Empty begin in expression context"));
                    }
                    self.expand_body(&xs[1..], body, nesting + 1, None)?;
                    continue;
                }
                Some("let-syntax" | "letrec-syntax") => {
                    let xs = form.proper()?;
                    if xs.len() < 2 {
                        return Err(error("Missing local syntax bindings"));
                    }
                    if xs.len() == 2 && body.expression && body.local {
                        return Err(error("Empty local syntax expression"));
                    }
                    let (names, inner) = self.with_syntax_scope(|c| {
                        let names = c.install_local_syntax(
                            &xs[1..],
                            kind.as_deref() == Some("letrec-syntax"),
                        )?;
                        if body.local && names.iter().any(|name| body.declared.contains_key(name)) {
                            return Err(error("Duplicate syntax and runtime binding"));
                        }
                        c.expand_body(&xs[2..], body, nesting + 1, None)?;
                        if body.local && names.iter().any(|name| body.declared.contains_key(name)) {
                            return Err(error("Duplicate syntax and runtime binding"));
                        }
                        Ok(names)
                    })?;
                    for (name, &id) in inner.bindings.iter() {
                        if !names.contains(name) {
                            self.remember_region_binding(
                                name,
                                IdentifierBinding::Macro(id),
                                false,
                            )?;
                            self.macro_scopes.last_mut().unwrap().bindings.set(
                                name,
                                id,
                                &self.expansion.cancellation,
                            )?;
                        }
                    }
                    continue;
                }
                Some("define-record-type" | "define-condition-type") => {
                    let expanded =
                        self.record_form(form, kind.as_deref() == Some("define-condition-type"))?;
                    if let Some(Datum::RecordSetup(setup)) = expanded.first() {
                        self.check_expansion_binding_change(&setup.name)?;
                        if body.declared.contains_key(&setup.name) {
                            return Err(Error::try_message(
                                ErrorKind::Syntax,
                                "Duplicate record binding",
                            ));
                        }
                        if body
                            .syntax_definitions
                            .try_set(
                                crate::syntax::identifier_text(&setup.name)?,
                                (),
                                "Cannot record record binding",
                            )?
                            .is_some()
                        {
                            return Err(Error::try_message(
                                ErrorKind::Syntax,
                                "Duplicate record binding",
                            ));
                        }
                        self.reserve_name(setup.rtd.clone(), body)?;
                        self.reserve_name(setup.rcd.clone(), body)?;
                        let descriptor = (
                            crate::syntax::identifier_text(self.slot_ref(&setup.rtd))?,
                            crate::syntax::identifier_text(self.slot_ref(&setup.rcd))?,
                        );
                        self.record_scopes.last_mut().unwrap().set(
                            &setup.name,
                            &descriptor.0,
                            &descriptor.1,
                            &self.expansion.cancellation,
                        )?;
                    }
                    self.expand_body(&expanded, body, nesting + 1, None)?;
                    continue;
                }
                Some("define-enumeration") => {
                    let define = self.enumeration_definition(form, body)?;
                    self.expand_body(&[define], body, nesting + 1, None)?;
                    continue;
                }
                Some("define-syntax") => {
                    if body.expression
                        && (body.local
                            || self.namespace.is_some()
                            || !self.interactive && self.imports.is_none())
                    {
                        return Err(error("Syntax definition after expression"));
                    }
                    let xs = form.proper()?;
                    if xs.len() != 3 {
                        return Err(error("Syntax definition requires name and transformer"));
                    }
                    let name = symbol(&xs[1])?;
                    self.check_expansion_binding_change(&name)?;
                    if body.declared.contains_key(&name) {
                        return Err(error("Duplicate syntax and runtime binding"));
                    }
                    // 记录名称本身可失败；交互模式下重复登记仍按原语义放行。
                    let duplicate = body
                        .syntax_definitions
                        .try_set(
                            crate::syntax::identifier_text(&name)?,
                            (),
                            "Cannot record syntax definition",
                        )?
                        .is_some();
                    if duplicate && !self.interactive {
                        return Err(error("Duplicate syntax and runtime binding"));
                    }
                    self.define_macro(name, &xs[2])?;
                    continue;
                }
                _ => {}
            }
            let names = if let Datum::RecordSetup(setup) = form {
                let mut names = Vec::new();
                names
                    .try_reserve_exact(2)
                    .map_err(|_| Error::allocation_failed("Cannot allocate record names"))?;
                names.push(crate::syntax::identifier_text(&setup.rtd)?);
                names.push(crate::syntax::identifier_text(&setup.rcd)?);
                names
            } else if kind.as_deref() == Some("define") {
                single_item(
                    self.definition(&form.proper()?[1..])?.0,
                    "Cannot allocate definition name",
                )?
            } else {
                Vec::new()
            };
            if names.is_empty() {
                if kind.as_deref() != Some("import") {
                    body.expression = true;
                }
            } else {
                if body.expression
                    && (body.local
                        || self.namespace.is_some()
                        || !self.interactive && self.imports.is_none())
                {
                    return Err(error("Definition after expression"));
                }
                for name in names {
                    if body.syntax_definitions.contains_key(&name) {
                        return Err(error("Duplicate syntax and runtime binding"));
                    }
                    // 定义名集合的增长同样可失败，失败时不发布该定义。
                    let duplicate = body
                        .definitions
                        .try_set(
                            crate::syntax::identifier_text(&name)?,
                            (),
                            "Cannot record body definition",
                        )?
                        .is_some();
                    if duplicate && !self.interactive {
                        return Err(error("Duplicate internal definition"));
                    }
                    self.reserve_name(name, body)?;
                }
            }
            if input_start.is_none() {
                syntax_rules::copy_work::datum(self, form)?;
            }
            let inner = self.copy_syntax_scopes(&self.macro_scopes[body.scope_depth..], 0)?;
            syntax_rules::copy_work::reserve_slots(self, &mut body.forms, 1)?;
            let staged = match input_start {
                Some(start) => StagedForm::Input(start + index),
                None => StagedForm::Expanded(form.try_copy(&self.expansion.cancellation)?),
            };
            body.forms.push((staged, inner));
        }
        Ok(())
    }
    fn definition(&self, args: &[Datum]) -> Result<(String, Datum)> {
        if args.is_empty() {
            return Err(error("Invalid define"));
        }
        match &args[0] {
            d if d.as_symbol().is_some() && args.len() <= 2 => Ok((
                symbol(d)?,
                match args.get(1) {
                    Some(rhs) => rhs.try_copy(&self.expansion.cancellation)?,
                    None => Datum::Unspecified,
                },
            )),
            Datum::List(xs, tail, _) if !xs.is_empty() && args.len() >= 2 => {
                let name = symbol(&xs[0])?;
                let params =
                    Datum::copy_list_tail(&xs[1..], tail.as_deref(), &self.expansion.cancellation)?;
                let mut body = Vec::new();
                body.try_reserve(2 + args.len() - 1)
                    .map_err(|_| Error::allocation_failed("Cannot retain definition body"))?;
                body.push(core_form("lambda"));
                body.push(params);
                for argument in &args[1..] {
                    body.push(argument.try_copy(&self.expansion.cancellation)?);
                }
                Ok((name, list(body)))
            }
            _ => Err(error("Invalid definition binding")),
        }
    }
    fn expr(&mut self, f: usize, d: &Datum, tail: bool, depth: usize) -> Result<()> {
        self.expr_with_definition(f, d, tail, depth, false)
    }
    fn expr_with_definition(
        &mut self,
        f: usize,
        d: &Datum,
        tail: bool,
        depth: usize,
        definition: bool,
    ) -> Result<()> {
        if self.nesting >= 256 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Compilation nesting limit exceeded",
            ));
        }
        if self.recursion >= self.limits.syntax_depth.saturating_mul(4) {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Compiler recursion limit exceeded",
            ));
        }
        self.recursion += 1;
        self.nesting += 1;
        let previous = self.location.clone();
        if let Some(span) = d.source() {
            self.location = Some(span.clone());
        }
        let mut result = self.expr_inner(f, d, tail, depth, definition);
        if let Err(failure) = &mut result {
            if failure.span.is_none() && !failure.diagnostic_allocation_failed {
                if let Some(span) = &self.location {
                    failure.set_diagnostic_span(span.clone());
                }
            }
        }
        self.location = previous;
        self.recursion -= 1;
        self.nesting -= 1;
        result
    }
    fn compile_do(&mut self, f: usize, args: &[Datum], tail: bool, depth: usize) -> Result<()> {
        let expanded = self.lower_do(args)?;
        // JVM的do直接生成递归对象；Rust的named-let多一层语法分发。
        self.at_nesting(self.nesting - 1, |compiler| {
            compiler.expr(f, &expanded, tail, depth + 1)
        })
    }
    fn lower_do(&mut self, args: &[Datum]) -> Result<Datum> {
        if args.len() < 2 {
            return Err(error("do requires bindings and termination clause"));
        }
        let bindings = args[0].proper()?;
        let test = args[1].proper()?;
        if test.is_empty() {
            return Err(error("do termination clause is empty"));
        }
        let name = self.fresh_syntax_key()?;
        let mut initial = Vec::new();
        let mut steps = vec![s(&name)];
        let mut names = BTreeSet::new();
        for binding in bindings {
            let binding = binding.proper()?;
            if !(2..=3).contains(&binding.len()) {
                return Err(error("Invalid do binding"));
            }
            let n = symbol(&binding[0])?;
            if !names.insert(n) {
                return Err(error("Duplicate do binding"));
            }
            initial.push(list(Datum::copy_items(
                &binding[..2],
                &self.expansion.cancellation,
            )?));
            steps.push(
                binding
                    .get(2)
                    .unwrap_or(&binding[0])
                    .try_copy(&self.expansion.cancellation)?,
            );
        }
        let mut success = vec![core_form("begin")];
        Datum::extend_copies(&mut success, &test[1..], &self.expansion.cancellation)?;
        let mut repeat = vec![core_form("begin")];
        Datum::extend_copies(&mut repeat, &args[2..], &self.expansion.cancellation)?;
        repeat.push(list(steps));
        let body = list(vec![
            core_form("if"),
            test[0].try_copy(&self.expansion.cancellation)?,
            if test.len() == 1 {
                Datum::Unspecified
            } else {
                list(success)
            },
            list(repeat),
        ]);
        let expanded = list(vec![core_form("let"), s(&name), list(initial), body]);
        Ok(expanded)
    }
    fn compile_lambda(
        &mut self,
        f: usize,
        args: &[Datum],
        _tail: bool,
        _depth: usize,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("lambda requires formals and body"));
        }
        self.compile_closure(f, &args[0], &args[1..])
    }
    fn compile_closure(&mut self, f: usize, formals: &Datum, body: &[Datum]) -> Result<()> {
        let id = self.prepare_closure(formals)?;
        self.finish_closure(f, id, body)
    }
    fn finish_closure(&mut self, f: usize, id: usize, body: &[Datum]) -> Result<()> {
        let result = self.body(id, body, true);
        self.pop_scope();
        result?;
        self.emit(id, Op::Return)?;
        self.emit(f, Op::Closure(id))?;
        Ok(())
    }
    fn prepare_closure(&mut self, formals: &Datum) -> Result<usize> {
        let mut params = Vec::new();
        let rest = match formals {
            d if d.as_symbol().is_some() => Some(symbol(d)?),
            Datum::List(xs, rest, _) => {
                params
                    .try_reserve_exact(xs.len())
                    .map_err(|_| Error::allocation_failed("Cannot retain closure parameters"))?;
                for x in xs {
                    params.push(symbol(x)?);
                }
                rest.as_deref().map(symbol).transpose()?
            }
            _ => return Err(error("Invalid lambda formals")),
        };
        self.prepare_parameter_scope(params, rest)
    }
    fn prepare_parameter_scope(
        &mut self,
        params: Vec<String>,
        rest: Option<String>,
    ) -> Result<usize> {
        self.open_parameter_function(params, rest)
    }
    fn compile_values(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
        sequential: bool,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("Values binding requires bindings and body"));
        }
        let bindings = args[0].proper()?;
        if sequential {
            self.compile_sequential_values(f, bindings, &args[1..], tail, depth)?;
        } else {
            let nesting = self.nesting;
            let mut scope = Vec::new();
            let mut groups = Vec::new();
            groups
                .try_reserve_exact(bindings.len())
                .map_err(|_| Error::allocation_failed("Cannot allocate values groups"))?;
            for (index, binding) in bindings.iter().enumerate() {
                let binding = binding.proper()?;
                if binding.len() != 2 {
                    return Err(error("Invalid values binding"));
                }
                let mut names = Vec::new();
                let rest = match &binding[0] {
                    d if d.as_symbol().is_some() => Some(symbol(d)?),
                    Datum::List(xs, rest, _) => {
                        names.try_reserve_exact(xs.len()).map_err(|_| {
                            Error::allocation_failed("Cannot allocate values formals")
                        })?;
                        for x in xs {
                            names.push(symbol(x)?);
                        }
                        rest.as_deref().map(symbol).transpose()?
                    }
                    _ => return Err(error("Invalid values formals")),
                };
                for name in names.iter().chain(rest.iter()) {
                    let index = scope
                        .binary_search(name)
                        .err()
                        .ok_or_else(|| error("Duplicate values binding"))?;
                    scope
                        .try_reserve(1)
                        .map_err(|_| Error::allocation_failed("Cannot grow values scope"))?;
                    scope.insert(index, crate::syntax::identifier_text(name)?);
                }
                self.at_nesting(
                    nesting
                        .saturating_add(index.saturating_mul(2))
                        .saturating_add(2),
                    |compiler| compiler.expr(f, &binding[1], false, depth + 1),
                )?;
                groups.push((names, rest));
            }
            let id = self.push_function_slot()?;
            self.push_scope(scope)?;
            for (names, rest) in &mut groups {
                for name in names {
                    *name = self.try_slot(name)?;
                }
                if let Some(name) = rest {
                    *name = self.try_slot(name)?;
                }
            }
            let result = self.at_nesting(
                nesting
                    .saturating_add(bindings.len().saturating_mul(2))
                    .saturating_add(3),
                |compiler| compiler.body(id, &args[1..], true),
            );
            self.pop_scope();
            result?;
            self.emit(id, Op::Return)?;
            self.emit(
                f,
                Op::BindValues {
                    function: id,
                    groups: self.share_value_groups(groups)?,
                    tail,
                },
            )?;
        }
        Ok(())
    }
    fn compile_cond(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
        fallback: Option<&Datum>,
    ) -> Result<()> {
        let mut ends = Vec::new();
        ends.try_reserve_exact(args.len())
            .map_err(|_| Error::allocation_failed("Cannot allocate cond jumps"))?;
        let mut has_else = false;
        for (i, clause) in args.iter().enumerate() {
            let clause = clause.proper()?;
            if clause.is_empty() {
                return Err(error("Empty cond clause"));
            }
            let is_else = self.keyword_ref(&clause[0]) == Some("else");
            if clause.get(1).and_then(|x| self.keyword_ref(x)) == Some("=>")
                && (is_else || clause.len() != 3)
            {
                return Err(error("Invalid cond recipient clause"));
            }
            if is_else {
                if i + 1 != args.len() || clause.len() < 2 {
                    return Err(error("Invalid cond else clause"));
                }
                has_else = true;
            } else {
                self.expr(f, &clause[0], false, depth + 1)?;
                self.emit(f, Op::Dup)?;
            }
            let failed = if is_else {
                None
            } else {
                Some(self.emit(f, Op::JumpFalse(0))?)
            };
            if !is_else && clause.len() == 3 && self.keyword_ref(&clause[1]) == Some("=>") {
                self.expr(f, &clause[2], false, depth + 1)?;
                self.emit(f, Op::Swap)?;
                self.emit(f, Op::Call(1, tail))?;
            } else if clause.len() > 1 {
                if !is_else {
                    self.emit(f, Op::Pop)?;
                }
                self.compile_begin(f, &clause[1..], tail, depth)?;
            }
            ends.push(self.emit(f, Op::Jump(0))?);
            if let Some(at) = failed {
                self.patch(f, at, self.functions[f].code.len())?;
                self.emit(f, Op::Pop)?;
            }
        }
        if !has_else {
            if let Some(fallback) = fallback {
                self.expr(f, fallback, tail, depth + 1)?;
            } else {
                self.emit(f, Op::Constant(RuntimeDatum::Unspecified))?;
            }
        }
        for at in ends {
            self.patch(f, at, self.functions[f].code.len())?;
        }
        Ok(())
    }
    fn compile_case(&mut self, f: usize, args: &[Datum], tail: bool, depth: usize) -> Result<()> {
        let [key, _, ..] = args else {
            return Err(error("case requires a key and at least one clause"));
        };
        let clauses = &args[1..];
        // JVM 先检查所有子句的结构，之后才编译表达式。
        let mut bodies = Vec::new();
        syntax_rules::copy_work::reserve_slots(self, &mut bodies, clauses.len())?;
        for clause in clauses {
            self.expansion.cancellation.check()?;
            let Some((head, body)) = clause.proper()?.split_first() else {
                return Err(clause.syntax_error("Empty case clause"));
            };
            let datums = if self.keyword_ref(head) == Some("else") {
                None
            } else {
                Some(head.proper()?)
            };
            if body.is_empty() {
                return Err(clause.syntax_error("case clause needs a body"));
            }
            bodies.push((datums, body));
        }
        // case 的键作为一个实参传入。即使只有 else，也必须检查键的值数。
        let name = self.fresh_syntax_key()?;
        let formal = Datum::Symbol(crate::syntax::identifier_text(&name)?, None);
        let dispatch =
            self.prepare_closure(&list(single_item(formal, "Cannot allocate case formal")?))?;
        let result = self.compile_case_dispatch(dispatch, &name, &bodies, depth);
        self.pop_scope();
        result?;
        self.emit(dispatch, Op::Return)?;
        self.emit(f, Op::Closure(dispatch))?;
        self.at_nesting(self.nesting + 1, |compiler| {
            compiler.expr(f, key, false, depth + 1)
        })?;
        self.emit(f, Op::Call(1, tail))?;
        Ok(())
    }
    fn compile_case_dispatch(
        &mut self,
        f: usize,
        name: &str,
        clauses: &[(Option<&[Datum]>, &[Datum])],
        depth: usize,
    ) -> Result<()> {
        self.emit(f, Op::Load(self.try_slot(name)?))?;
        let nesting = self.nesting;
        let mut ends = Vec::new();
        ends.try_reserve_exact(clauses.len())
            .map_err(|_| Error::allocation_failed("Cannot allocate case jumps"))?;
        let mut has_else = false;
        for (i, &(datums, body)) in clauses.iter().enumerate() {
            let failed = if let Some(datums) = datums {
                let datums = Datum::runtime_items(datums)?;
                self.emit(f, Op::Dup)?;
                self.emit(f, Op::CaseMatch(datums))?;
                Some(self.emit(f, Op::JumpFalse(0))?)
            } else {
                if i + 1 != clauses.len() {
                    return Err(error("else must be last and have a body"));
                }
                has_else = true;
                None
            };
            self.emit(f, Op::Pop)?;
            self.at_nesting(nesting + 3, |compiler| {
                compiler.compile_begin(f, body, true, depth)
            })?;
            ends.push(self.emit(f, Op::Jump(0))?);
            if let Some(at) = failed {
                self.patch(f, at, self.functions[f].code.len())?;
            }
        }
        if !has_else {
            self.emit(f, Op::Pop)?;
            self.emit(f, Op::Constant(RuntimeDatum::Unspecified))?;
        }
        for at in ends {
            self.patch(f, at, self.functions[f].code.len())?;
        }
        Ok(())
    }
    fn compile_bindings(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
        sequential: bool,
        sequential_recursive: bool,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("Binding form requires bindings and body"));
        }
        let bindings = args[0].proper()?;
        if bindings.len() > 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Binding count limit exceeded",
            ));
        }
        let mut initializers = Vec::new();
        initializers
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::allocation_failed("Cannot retain binding initializers"))?;
        // Keep lexical order for generated slots and source order for evaluating initializers.
        let mut scope = Vec::<String>::new();
        if !sequential {
            scope
                .try_reserve_exact(bindings.len())
                .map_err(|_| Error::allocation_failed("Cannot retain recursive binding names"))?;
        }
        for binding in bindings {
            let pair = binding.proper()?;
            if pair.len() != 2 {
                return Err(error("Invalid let binding"));
            }
            let name = pair[0]
                .as_symbol()
                .ok_or_else(|| error("Expected identifier"))?;
            if !sequential {
                match scope.binary_search_by(|prior| prior.as_str().cmp(name)) {
                    Ok(_) => return Err(error("Duplicate binding")),
                    Err(at) => scope.insert(at, crate::syntax::identifier_text(name)?),
                }
            }
            initializers.push((name, &pair[1]));
        }
        if sequential {
            self.compile_sequential_bindings(f, &initializers, &args[1..], tail, depth)?;
        } else {
            self.compile_recursive_bindings(
                f,
                scope,
                &initializers,
                &args[1..],
                tail,
                depth,
                sequential_recursive,
            )?;
        }
        Ok(())
    }
    fn compile_guard(&mut self, f: usize, args: &[Datum], tail: bool, depth: usize) -> Result<()> {
        let expanded = self.lower_guard(args)?;
        self.expr(f, &expanded, tail, depth + 1)
    }
    fn lower_guard(&mut self, args: &[Datum]) -> Result<Datum> {
        if args.len() < 2 {
            return Err(error("guard requires a condition binding and body"));
        }
        let spec = args[0].proper()?;
        if spec.is_empty() {
            return Err(error("guard requires a condition variable"));
        }
        symbol(&spec[0])?;
        let escape = s(&self.fresh_syntax_key()?);
        let resume = s(&self.fresh_syntax_key()?);
        let condition = s(&self.fresh_syntax_key()?);
        let results = s(&self.fresh_syntax_key()?);
        let lambda = |formals: Datum, body: Vec<Datum>| {
            let mut xs = vec![core_form("lambda"), formals];
            xs.extend(body);
            list(xs)
        };
        let thunk = |body: Datum| lambda(list(vec![]), vec![body]);
        let reraise = Self::intrinsic(
            "raise-continuable",
            vec![condition.try_copy(&self.expansion.cancellation)?],
        );
        let fallback = list(vec![
            resume.try_copy(&self.expansion.cancellation)?,
            thunk(reraise),
        ]);
        // Classify else and => when the handler lambda's parameter is in scope.
        let mut dispatch = vec![core_form("guard-dispatch"), fallback];
        Datum::extend_copies(&mut dispatch, &spec[1..], &self.expansion.cancellation)?;
        let dispatch = list(vec![
            lambda(
                list(vec![spec[0].try_copy(&self.expansion.cancellation)?]),
                vec![list(dispatch)],
            ),
            condition.try_copy(&self.expansion.cancellation)?,
        ]);
        let jump = list(vec![
            escape.try_copy(&self.expansion.cancellation)?,
            thunk(dispatch),
        ]);
        let handler_result =
            Self::intrinsic("call/cc", vec![lambda(list(vec![resume]), vec![jump])]);
        let handler = lambda(list(vec![condition]), vec![list(vec![handler_result])]);
        let apply_values = Self::intrinsic(
            "apply",
            vec![
                Datum::Builtin("values"),
                results.try_copy(&self.expansion.cancellation)?,
            ],
        );
        let success = lambda(
            results,
            vec![list(vec![
                escape.try_copy(&self.expansion.cancellation)?,
                thunk(apply_values),
            ])],
        );
        let body = Self::intrinsic(
            "call-with-values",
            vec![
                lambda(
                    list(vec![]),
                    Datum::copy_items(&args[1..], &self.expansion.cancellation)?,
                ),
                success,
            ],
        );
        let handle = Self::intrinsic("with-exception-handler", vec![handler, thunk(body)]);
        let protect = Self::intrinsic("call/cc", vec![lambda(list(vec![escape]), vec![handle])]);
        Ok(list(vec![protect]))
    }
    fn expr_inner(
        &mut self,
        f: usize,
        d: &Datum,
        tail: bool,
        depth: usize,
        definition: bool,
    ) -> Result<()> {
        if self.transformer_depth > 0 {
            let used = if let Datum::List(items, _, _) = d {
                items.first()
            } else {
                Some(d)
            };
            if let Some(used) = used {
                self.remember_expansion_use(used)?;
            }
        }
        if depth > self.limits.syntax_depth.saturating_mul(2) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Expansion depth limit exceeded",
            ));
        }
        if let Some(expanded) = self.expand_head(d)? {
            return self.expr_with_definition(f, &expanded, tail, depth + 1, definition);
        }
        match d {
            Datum::PatternBody(body) => {
                self.push_pattern_scope(body)?;
                let result = self.expr(f, &body.expression, tail, depth + 1);
                self.pattern_scopes.pop();
                result
            }
            Datum::RecordSetup(setup) => self.compile_record_setup(f, setup, depth, definition),
            Datum::List(xs, dotted, _) => {
                if dotted.is_some() || xs.is_empty() {
                    return Err(error("Invalid application"));
                }
                if let [Datum::Core("guard-dispatch"), fallback, clauses @ ..] = xs.as_slice() {
                    return self.compile_cond(f, clauses, tail, depth, Some(fallback));
                }
                let keyword = self.keyword_ref(&xs[0]);
                let args = &xs[1..];
                match keyword {
                    None => self.compile_application(f, xs, tail, depth),
                    Some("if") => self.compile_if(f, args, tail, depth),
                    Some("begin") => self.compile_begin(f, args, tail, depth),
                    Some("lambda") => self.compile_lambda(f, args, tail, depth),
                    Some("do") => self.compile_do(f, args, tail, depth),
                    Some("cond") => {
                        if args.is_empty() {
                            return Err(error("cond requires at least one clause"));
                        }
                        self.compile_cond(f, args, tail, depth, None)
                    }
                    Some("case") => self.compile_case(f, args, tail, depth),
                    Some("guard") => self.compile_guard(f, args, tail, depth),
                    Some("when" | "unless") => {
                        self.compile_conditional_body(f, args, tail, depth, keyword == Some("when"))
                    }
                    Some("let") if args.first().is_some_and(|arg| arg.as_symbol().is_some()) => {
                        self.compile_named_bindings(f, args, tail, depth)
                    }
                    Some("let") => self.compile_parallel_bindings(f, args, tail, depth),
                    Some("let*" | "letrec" | "letrec*") => self.compile_bindings(
                        f,
                        args,
                        tail,
                        depth,
                        keyword == Some("let*"),
                        keyword == Some("letrec*"),
                    ),
                    Some("let*-values") => {
                        if args.len() < 2 {
                            return Err(error("Values binding requires bindings and body"));
                        }
                        self.compile_sequential_values(
                            f,
                            args[0].proper()?,
                            &args[1..],
                            tail,
                            depth,
                        )
                    }
                    Some("let-values") => self.compile_values(f, args, tail, depth, false),
                    Some("let-syntax" | "letrec-syntax") => {
                        self.local_syntax(f, args, keyword == Some("letrec-syntax"), tail, depth)
                    }
                    Some("define") => self.compile_definition(f, args, depth, definition),
                    Some("and" | "or") => {
                        self.compile_short_circuit(f, args, tail, depth, keyword == Some("and"))
                    }
                    _ => self.compile_other(f, xs, tail, depth, definition),
                }
            }
            _ => self.compile_atom(f, d),
        }
    }
    fn compile_record_setup(
        &mut self,
        f: usize,
        setup: &RecordSetup,
        depth: usize,
        definition: bool,
    ) -> Result<()> {
        if !definition {
            return Err(error("Record definition outside body"));
        }
        // 名称先登记供后续宏引用，初始化表达式仍使用声明前的记录环境。
        let records = core::mem::replace(
            &mut self.record_scopes,
            RecordScope::snapshot(&setup.initializer_records)?,
        );
        let result = self.compile_record_initializers(f, setup, depth);
        self.record_scopes = records;
        result?;
        let rtd = self.slot(&setup.rtd);
        let rcd = self.slot(&setup.rcd);
        self.record_scopes.last_mut().unwrap().set(
            &setup.name,
            &rtd,
            &rcd,
            &self.expansion.cancellation,
        )?;
        Ok(())
    }
    fn compile_record_initializers(
        &mut self,
        f: usize,
        setup: &RecordSetup,
        depth: usize,
    ) -> Result<()> {
        self.expr(f, &setup.type_expression, false, depth + 1)?;
        self.emit(f, self.definition_op(&setup.rtd)?)?;
        self.emit(f, Op::Pop)?;
        self.expr(f, &setup.constructor_expression, false, depth + 1)?;
        self.emit(f, self.definition_op(&setup.rcd)?)?;
        Ok(())
    }
    fn definition_op(&self, name: &str) -> Result<Op> {
        if self.scopes.is_empty()
            && self.namespace.is_none()
            && (self.interactive || self.imports.is_none())
        {
            Ok(Op::Define(self.try_slot(name)?))
        } else {
            Ok(Op::Initialize(self.try_slot(name)?))
        }
    }
    fn compile_atom(&mut self, f: usize, d: &Datum) -> Result<()> {
        if d.as_symbol()
            .is_some_and(|name| self.pattern_dimension(name).is_some())
        {
            return Err(error("Pattern variable outside a syntax template"));
        }
        if d.as_symbol()
            .is_some_and(|name| !self.globals.contains_key(name))
            && self.record_reference(d).is_ok()
        {
            return Err(error("Record name used as a value"));
        }
        if matches!(d, Datum::Vector(_, _)) {
            return Err(error("Vector datum requires quote in expression context"));
        }
        self.emit(
            f,
            match d {
                Datum::Builtin(name) => Op::Builtin(name),
                Datum::SyntaxPlan(plan) => Op::SyntaxPlan(crate::syntax::syntax_box(
                    plan.try_copy(&self.expansion.cancellation)?,
                )?),
                Datum::Symbol(n, _) => self.reference(n)?,
                Datum::Identifier(_) => match self.identifier_binding(d)? {
                    IdentifierBinding::Runtime(slot) if slot.starts_with("\0native:") => {
                        Op::NativeHost(
                            slot[8..]
                                .parse()
                                .map_err(|_| error("Invalid native binding"))?,
                        )
                    }
                    IdentifierBinding::Runtime(slot) => Op::Load(slot),
                    IdentifierBinding::Standard(name) => Op::Standard(name),
                    IdentifierBinding::Unbound(name) if self.imports.is_none() => Op::Load(name),
                    _ => return Err(error("Identifier is not a runtime binding")),
                },
                _ => Op::Constant(d.runtime()?),
            },
        )?;
        Ok(())
    }
    fn compile_if(&mut self, f: usize, args: &[Datum], tail: bool, depth: usize) -> Result<()> {
        if !(2..=3).contains(&args.len()) {
            return Err(error("if expects 2 or 3 operands"));
        }
        self.expr(f, &args[0], false, depth + 1)?;
        let jf = self.emit(f, Op::JumpFalse(0))?;
        self.expr(f, &args[1], tail, depth + 1)?;
        let end = self.emit(f, Op::Jump(0))?;
        self.patch(f, jf, self.functions[f].code.len())?;
        self.expr(
            f,
            args.get(2).unwrap_or(&Datum::Unspecified),
            tail,
            depth + 1,
        )?;
        self.patch(f, end, self.functions[f].code.len())?;
        Ok(())
    }
    fn compile_begin(&mut self, f: usize, args: &[Datum], tail: bool, depth: usize) -> Result<()> {
        if args.is_empty() {
            return Err(error("Empty begin in expression context"));
        }
        for (i, x) in args.iter().enumerate() {
            self.expr(f, x, tail && i + 1 == args.len(), depth + 1)?;
            if i + 1 < args.len() {
                self.emit(f, Op::Pop)?;
            }
        }
        Ok(())
    }
    fn compile_definition(
        &mut self,
        f: usize,
        args: &[Datum],
        depth: usize,
        definition: bool,
    ) -> Result<()> {
        if !definition {
            return Err(error("Definition outside a body definition context"));
        }
        let (name, rhs) = self.definition(args)?;
        self.expr(f, &rhs, false, depth + 1)?;
        self.emit(f, self.definition_op(&name)?)?;
        Ok(())
    }

    fn compile_short_circuit(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
        and: bool,
    ) -> Result<()> {
        if args.is_empty() {
            self.emit(f, Op::Constant(RuntimeDatum::Boolean(and)))?;
        } else {
            let mut ends = Vec::new();
            ends.try_reserve_exact(args.len())
                .map_err(|_| Error::allocation_failed("Cannot allocate short-circuit jumps"))?;
            for (i, x) in args.iter().enumerate() {
                self.expr(f, x, tail && i + 1 == args.len(), depth + 1)?;
                if i + 1 < args.len() {
                    // Keep the tested value for the short-circuit result.
                    self.emit(f, Op::Dup)?;
                    let jf = self.emit(f, Op::JumpFalse(0))?;
                    if and {
                        self.emit(f, Op::Pop)?;
                        ends.push(jf);
                    } else {
                        let done = self.emit(f, Op::Jump(0))?;
                        ends.push(done);
                        self.patch(f, jf, self.functions[f].code.len())?;
                        self.emit(f, Op::Pop)?;
                    }
                }
            }
            for at in ends {
                self.patch(f, at, self.functions[f].code.len())?;
            }
        }
        Ok(())
    }

    fn compile_other(
        &mut self,
        f: usize,
        xs: &[Datum],
        tail: bool,
        depth: usize,
        definition: bool,
    ) -> Result<()> {
        let args = &xs[1..];
        let keyword = self.keyword_ref(&xs[0]);
        match keyword {
            Some("delay") => {
                if args.len() != 1 {
                    return Err(error("delay requires one expression"));
                }
                let thunk = list(vec![
                    core_form("lambda"),
                    list(vec![]),
                    args[0].try_copy(&self.expansion.cancellation)?,
                ]);
                let expanded = Self::intrinsic("%make-promise", vec![thunk]);
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("buffer-mode" | "eol-style" | "error-handling-mode") => {
                let valid: &[&str] = match keyword.unwrap() {
                    "buffer-mode" => &["none", "line", "block"],
                    "eol-style" => &["none", "lf", "cr", "crlf", "nel", "crnel", "ls"],
                    _ => &["ignore", "raise", "replace"],
                };
                if args.len() != 1 || !args[0].as_symbol().is_some_and(|s| valid.contains(&s)) {
                    return Err(error("Invalid port option syntax"));
                }
                self.emit(
                    f,
                    Op::Constant(RuntimeDatum::symbol(args[0].as_symbol().unwrap())),
                )?;
            }
            Some("file-options") => {
                if args.iter().any(|x| {
                    !matches!(x.as_symbol(), Some("no-create" | "no-fail" | "no-truncate"))
                }) {
                    return Err(Error::try_message(ErrorKind::Syntax, "Invalid file option"));
                }
                let quoted = list(vec![
                    core_form("quote"),
                    list(Datum::copy_items(args, &self.expansion.cancellation)?),
                ]);
                self.expr(
                    f,
                    &Self::intrinsic("%file-options", vec![quoted]),
                    tail,
                    depth + 1,
                )?;
            }
            Some("endianness") => {
                if args.len() != 1 || !matches!(args[0].as_symbol(), Some("little" | "big")) {
                    return Err(error("Invalid endianness syntax"));
                }
                self.emit(
                    f,
                    Op::Constant(RuntimeDatum::symbol(args[0].as_symbol().unwrap())),
                )?;
            }
            Some("record-type-descriptor" | "record-constructor-descriptor") => {
                if args.len() != 1 {
                    return Err(error("Expected syntactic record name"));
                }
                let (rtd, rcd) = self.record_reference(&args[0]).cloned().map_err(error)?;
                if keyword == Some("record-type-descriptor") {
                    self.emit(
                        f,
                        if rtd.starts_with('&') {
                            Op::Standard(rtd)
                        } else {
                            Op::Load(rtd)
                        },
                    )?;
                } else if !rcd.is_empty() {
                    self.emit(f, Op::Load(rcd))?;
                } else {
                    self.expr(
                        f,
                        &Self::intrinsic(
                            "make-record-constructor-descriptor",
                            vec![
                                list(vec![
                                    core_form("record-type-descriptor"),
                                    args[0].try_copy(&self.expansion.cancellation)?,
                                ]),
                                Datum::Boolean(false, None),
                                Datum::Boolean(false, None),
                            ],
                        ),
                        tail,
                        depth + 1,
                    )?;
                }
            }
            Some("quote") => {
                if args.len() != 1 {
                    return Err(error("quote needs one datum"));
                }
                self.emit(f, Op::Constant(args[0].runtime()?))?;
            }
            Some("syntax") => {
                if args.len() != 1 {
                    return Err(error("syntax requires one template"));
                }
                let expanded = self.syntax_template(&args[0])?;
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("syntax-case") => {
                let expanded = self.syntax_case(args)?;
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("with-syntax") => {
                let expanded = self.with_syntax(args)?;
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("quasisyntax") => {
                if args.len() != 1 {
                    return Err(error("quasisyntax requires one template"));
                }
                let expanded = self.quasisyntax(&args[0])?;
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("unsyntax" | "unsyntax-splicing") => {
                return Err(error("Unsyntax outside quasisyntax"));
            }
            Some("quasiquote") => {
                if args.len() != 1 {
                    return Err(error("quasiquote requires one operand"));
                }
                let expanded = self.qq(&args[0], 1, 0)?;
                self.expr(f, &expanded, tail, depth + 1)?;
            }
            Some("unquote" | "unquote-splicing") => {
                return Err(error("Unquote outside quasiquote"));
            }
            Some("assert") => {
                if args.len() != 1 {
                    return Err(error("assert requires one operand"));
                }
                self.expr(f, &args[0], false, depth + 1)?;
                self.emit(f, Op::Dup)?;
                let failed = self.emit(f, Op::JumpFalse(0))?;
                let done = self.emit(f, Op::Jump(0))?;
                self.patch(f, failed, self.functions[f].code.len())?;
                self.emit(f, Op::Pop)?;
                let failure = Self::intrinsic(
                    "assertion-violation",
                    vec![
                        Datum::Constant(RuntimeDatum::Boolean(false)),
                        Datum::Literal(RuntimeDatum::String("Assertion failed".into()), None),
                        Datum::Constant(args[0].runtime()?),
                    ],
                );
                self.expr(f, &failure, tail, depth + 1)?;
                self.patch(f, done, self.functions[f].code.len())?;
            }
            Some("set!") => {
                if args.len() != 2 {
                    return Err(error("set! requires identifier and value"));
                }
                let name = symbol(&args[0])?;
                if self.pattern_dimension(&name).is_some() {
                    return Err(error("Cannot assign a pattern variable"));
                }
                let binding = self.identifier_binding(&args[0])?;
                let imported = match &binding {
                    IdentifierBinding::Standard(_) | IdentifierBinding::Syntax(_) => true,
                    IdentifierBinding::Runtime(slot) => {
                        !self
                            .scopes
                            .iter()
                            .any(|scope| scope.values().any(|s| s == slot))
                            && self.imports.as_ref().is_some_and(|imports| {
                                imports.values().any(|entry| &entry.canonical == slot)
                            })
                    }
                    _ => false,
                };
                if self.imports.is_some() && matches!(binding, IdentifierBinding::Unbound(_)) {
                    return Err(error("Cannot assign unbound identifier"));
                }
                if imported
                    || !self
                        .scopes
                        .iter()
                        .rev()
                        .any(|scope| scope.contains_key(&name))
                        && self
                            .imports
                            .as_ref()
                            .is_some_and(|imports| imports.contains_key(&name))
                {
                    return Err(Error::try_formatted_message(
                        ErrorKind::Compile,
                        format_args!("Cannot assign an imported binding: {name}"),
                    ));
                }
                self.expr(f, &args[1], false, depth + 1)?;
                let slot = if let Datum::Identifier(_) = &args[0] {
                    if let IdentifierBinding::Runtime(slot) = binding {
                        slot
                    } else {
                        self.try_slot(&name)?
                    }
                } else {
                    self.try_slot(&name)?
                };
                self.emit(f, Op::Set(slot))?;
            }
            Some("case-lambda") => {
                for clause in args {
                    let clause = clause.proper()?;
                    let mut lambda =
                        single_item(core_form("lambda"), "Cannot allocate case-lambda form")?;
                    Datum::extend_copies(&mut lambda, clause, &self.expansion.cancellation)?;
                    self.expr(f, &list(lambda), false, depth + 1)?;
                }
                self.emit(f, Op::CaseLambda(args.len()))?;
            }
            Some("import") => {
                if f != 0 || !definition {
                    return Err(error("Import declaration outside program body"));
                }
                self.emit(f, Op::Constant(RuntimeDatum::Unspecified))?;
            }
            Some("syntax-rules" | "identifier-syntax") if self.transformer_depth > 0 => {
                let transformer = syntax_rules::Transformer::parse(
                    self,
                    &list(Datum::copy_items(xs, &self.expansion.cancellation)?),
                )?;
                self.emit(
                    f,
                    Op::SyntaxPlan(crate::syntax::syntax_box(crate::syntax::Plan::Derived(
                        transformer,
                    ))?),
                )?;
            }
            Some("define-syntax" | "syntax-rules" | "library") => {
                return Err(Error::try_message(
                    ErrorKind::Unsupported,
                    "Syntax is tracked but not implemented yet",
                ));
            }
            _ => self.compile_application(f, xs, tail, depth)?,
        }
        Ok(())
    }
    fn compile_application(
        &mut self,
        f: usize,
        xs: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        for x in xs {
            self.expr(f, x, false, depth + 1)?;
        }
        self.emit(f, Op::Call(xs.len() - 1, tail))?;
        Ok(())
    }
    fn compile_conditional_body(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
        when: bool,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("Conditional body missing"));
        }
        let mut body = single_item(core_form("begin"), "Cannot allocate conditional body")?;
        Datum::extend_copies(&mut body, &args[1..], &self.expansion.cancellation)?;
        let body = list(body);
        let mut form = Vec::new();
        form.try_reserve_exact(4)
            .map_err(|_| Error::allocation_failed("Cannot allocate conditional form"))?;
        form.push(core_form("if"));
        form.push(args[0].try_copy(&self.expansion.cancellation)?);
        let (yes, no) = if when {
            (body, Datum::Unspecified)
        } else {
            (Datum::Unspecified, body)
        };
        form.push(yes);
        form.push(no);
        let expanded = list(form);
        self.expr(f, &expanded, tail, depth + 1)
    }
}

#[cfg(test)]
mod record_clause_storage {
    use crate::{ErrorKind, Vm};
    #[test]
    fn record_clause_storage_rejects_repetition_and_conflicting_parents() {
        let mut vm = Vm::default();
        for clause in [
            "fields",
            "parent base",
            "parent-rtd #f #f",
            "protocol values",
            "sealed #f",
            "opaque #t",
            "nongenerative",
        ] {
            let source =
                alloc::format!("(import (rnrs)) (define-record-type r ({clause}) ({clause}))");
            let error = vm.eval(&source).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Syntax, "{source}");
            assert!(
                error.message.contains("Duplicate record clause"),
                "{source} {error}"
            );
        }
        for clauses in [
            "(parent base) (parent-rtd #f #f)",
            "(parent-rtd #f #f) (parent base)",
        ] {
            let source = alloc::format!("(import (rnrs)) (define-record-type r {clauses})");
            assert_eq!(vm.eval(&source).unwrap_err().kind, ErrorKind::Syntax);
        }
        assert_eq!(vm.eval("(import (rnrs)) (define-record-type r (opaque #f) (fields x) (sealed #t)) (r-x (make-r 42))").unwrap().values,["42"]);
    }
}
#[cfg(test)]
mod expansion_output_boundary_tests {
    use crate::{ErrorKind, Vm};
    use alloc::format;

    #[test]
    fn wrapped_transformer_output_has_a_fresh_fixed_node_budget() {
        let mut vm = Vm::default();
        for count in [99995, 99996, 99997, 100001] {
            let source = format!(
                "(import (rnrs)) (define-syntax m (lambda (s) \
                (datum->syntax #'m (list 'quote (make-vector {count} 0))))) (vector-length (m))"
            );
            let result = vm.eval(&source);
            if count <= 99996 {
                assert_eq!(result.unwrap().values, [format!("{count}")]);
            } else {
                assert_eq!(result.unwrap_err().kind, ErrorKind::Restriction);
            }
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn separate_transformer_results_do_not_share_the_fixed_node_counter() {
        let mut vm = Vm::default();
        let source = "(import (rnrs)) (define-syntax m (lambda (s) \
            (datum->syntax #'m (list 'quote (make-vector 60000 0))))) \
            (let ((a (m)) (b (m))) (+ (vector-length a) (vector-length b)))";
        assert_eq!(vm.eval(source).unwrap().values, ["120000"]);
    }

    #[test]
    fn unwrapped_aggregate_output_uses_the_same_per_conversion_counter() {
        let mut vm = Vm::default();
        for count in [99993, 99994, 99995, 99996, 99997] {
            let source = format!(
                "(import (rnrs)) (define-syntax m (lambda (s) \
                (list #'quote (make-vector {count} 0)))) (vector-length (m))"
            );
            // value(root), two spine visits, wrapped quote(value+datum), vector(value).
            if count <= 99994 {
                assert_eq!(vm.eval(&source).unwrap().values, [format!("{count}")]);
            } else {
                assert_eq!(vm.eval(&source).unwrap_err().kind, ErrorKind::Restriction);
            }
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
}

#[cfg(test)]
mod local_syntax_limit_tests {
    use crate::{ErrorKind, Vm};
    use alloc::{format, string::String, vec::Vec};

    #[test]
    fn local_syntax_binding_counts_match_the_fixed_128_limit() {
        let mut vm = Vm::default();
        for form in ["let-syntax", "letrec-syntax"] {
            for count in [0, 1, 128, 129, 256] {
                let bindings = (0..count)
                    .map(|i| format!("(m{i} (syntax-rules () ((_) 1)))"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let source = format!("(import (rnrs)) ({form} ({bindings}) (display \"body\") 42)");
                let result = vm.eval(&source);
                if count <= 128 {
                    let result = result.unwrap();
                    assert_eq!(result.values, ["42"]);
                    assert_eq!(result.output, "body");
                } else {
                    assert_eq!(result.unwrap_err().kind, ErrorKind::Restriction);
                    assert!(vm.captured_output().is_empty());
                }
                assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            }
        }
    }

    #[test]
    fn oversized_syntax_binding_count_precedes_invalid_element_validation() {
        let mut vm = Vm::default();
        for form in ["let-syntax", "letrec-syntax"] {
            let mut bindings = String::from("1");
            for i in 0..128 {
                bindings.push_str(&format!(" (m{i} (syntax-rules () ((_) 1)))"));
            }
            let source =
                format!("(import (rnrs)) ({form} ({bindings}) (display \"must-not-run\") 42)");
            assert_eq!(vm.eval(&source).unwrap_err().kind, ErrorKind::Restriction);
            assert!(vm.captured_output().is_empty());
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }
}

#[cfg(test)]
#[path = "compiler_input_budget_tests.rs"]
mod input_budget_tests;

#[cfg(test)]
#[path = "transformer_sharing_tests.rs"]
mod transformer_sharing_tests;

#[cfg(all(test, feature = "std"))]
#[test]
fn shared_owners_concurrent_instruction_consumers_transfer_the_buffer_once() {
    use std::sync::Barrier;
    for _ in 0..32 {
        let code: Instructions = alloc::vec![Op::Return; 4096].into();
        let copies: Vec<_> = (0..7)
            .map(|_| code.clone())
            .chain(core::iter::once(code.clone()))
            .collect();
        drop(code);
        let gate = Barrier::new(copies.len());
        std::thread::scope(|scope| {
            let mut threads = Vec::new();
            for copy in copies {
                let gate = &gate;
                threads.push(scope.spawn(move || {
                    gate.wait();
                    copy.into_unique_ops().len()
                }));
            }
            let mut results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
            results.sort_unstable();
            assert_eq!(results, [0, 0, 0, 0, 0, 0, 0, 4096]);
        });
    }
}
