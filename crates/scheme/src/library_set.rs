use crate::standard_libraries::STANDARD;
use crate::{Datum, Error, ErrorKind, Limits, Result};
use crate::{env_bindings::OrderedBindings, name_table::NameTable};
use alloc::vec::Vec;

/// A fixed set of R6RS libraries for one VM. Names use the suffix after `rnrs`.
/// The default enables all libraries; `only` always includes `base`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibrarySet {
    selected: Option<Selection>,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Selection([u8; STANDARD.len().div_ceil(8)]);

impl Selection {
    fn contains(&self, index: usize) -> bool {
        self.0[index / 8] & (1 << (index % 8)) != 0
    }
}

impl core::fmt::Debug for Selection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_set()
            .entries(
                STANDARD
                    .iter()
                    .enumerate()
                    .filter_map(|(i, entry)| self.contains(i).then_some(entry.0)),
            )
            .finish()
    }
}

impl LibrarySet {
    pub fn only(names: &[&str]) -> Result<Self> {
        let mut selected = Selection::default();
        for name in core::iter::once("base").chain(names.iter().copied()) {
            let Some(index) = STANDARD.iter().position(|entry| entry.0 == name) else {
                return Err(Error::try_message(
                    ErrorKind::Library,
                    "Unknown configured standard library",
                ));
            };
            selected.0[index / 8] |= 1 << (index % 8);
        }
        Ok(Self {
            selected: Some(selected),
        })
    }

    pub fn is_full(&self) -> bool {
        self.selected.is_none()
    }

    pub fn contains(&self, name: &str) -> bool {
        STANDARD
            .iter()
            .position(|entry| entry.0 == name)
            .is_some_and(|index| self.includes_index(index))
    }

    fn includes_index(&self, index: usize) -> bool {
        self.selected.as_ref().is_none_or(|set| set.contains(index))
    }

    fn enabled_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        STANDARD
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| self.includes_index(index).then_some(entry.0))
    }

    /// 兼容旧宿主。若无法分配结果将 panic，受限环境请用 [Self::try_names]。
    pub fn names(&self) -> Vec<&'static str> {
        self.try_names().expect("Cannot allocate library names")
    }

    /// 按标准库声明顺序返回已启用的名称。
    pub fn try_names(&self) -> Result<Vec<&'static str>> {
        let mut names = Vec::new();
        names
            .try_reserve_exact(self.enabled_names().count())
            .map_err(storage_error)?;
        names.extend(self.enabled_names());
        Ok(names)
    }

    pub(crate) fn syntax_enabled(&self, name: &str) -> bool {
        self.is_full()
            || !crate::standard_libraries::STANDARD
                .iter()
                .any(|entry| entry.2.contains(&name))
            || crate::standard_libraries::STANDARD
                .iter()
                .any(|entry| self.contains(entry.0) && entry.2.contains(&name))
    }

    fn exports(&self) -> Result<Vec<&'static str>> {
        let mut names = Vec::new();
        for (index, &(_, values, syntax)) in STANDARD.iter().enumerate() {
            if self.includes_index(index) {
                names
                    .try_reserve(values.len() + syntax.len())
                    .map_err(storage_error)?;
                names.extend_from_slice(values);
                names.extend_from_slice(syntax);
            }
        }
        names.sort_unstable();
        names.dedup();
        Ok(names)
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn import_set(
        &self,
        form: &Datum,
        cancellation: &crate::Cancellation,
    ) -> Result<crate::libraries::Imports> {
        crate::libraries::import_set_with_resources(
            form,
            0,
            &mut |reference| crate::libraries::configured_reference(reference, self),
            None,
            cancellation,
            &crate::libraries::ResolutionWork::default(),
        )
    }

    pub(crate) fn implicit_imports(
        &self,
        cancellation: &crate::Cancellation,
    ) -> Result<crate::libraries::Imports> {
        let mut imports = crate::libraries::Imports::new();
        let mut staged = crate::libraries::Imports::new();
        let mut entries = crate::libraries::Imports::new().into_iter();
        self.implicit_imports_retained(cancellation, &mut imports, &mut staged, &mut entries)?;
        Ok(imports)
    }

    pub(crate) fn implicit_imports_retained(
        &self,
        cancellation: &crate::Cancellation,
        imports: &mut crate::libraries::Imports,
        staged: &mut crate::libraries::Imports,
        entries: &mut crate::name_table::IntoEntries<crate::libraries::Binding>,
    ) -> Result<()> {
        for name in self.enabled_names() {
            cancellation.check()?;
            let mut parts = Vec::new();
            parts
                .try_reserve_exact(name.split(' ').count() + 1)
                .map_err(|_| Error::allocation_failed("Cannot retain implicit library name"))?;
            parts.push("rnrs");
            parts.extend(name.split(' '));
            crate::libraries::standard_imports_into(&parts, None, self, staged)?;
            *entries = core::mem::take(staged).into_iter();
            // Standard-library phases here are only Run, Expand or RunExpand;
            // an individual rejected entry cannot own an arbitrary phase tree.
            for (name, mut binding) in entries.by_ref() {
                binding.phases = binding.phases.union(&crate::libraries::Phases::RunExpand)?;
                imports.try_insert(name, binding)?;
            }
        }
        Ok(())
    }

    pub(crate) fn bootstrap(&self) -> Result<Bootstrap> {
        let exports = self.exports()?;
        Definitions::read()?.resolve(self, exports)
    }
}

fn storage_error(_: alloc::collections::TryReserveError) -> Error {
    Error::allocation_failed("Bootstrap storage allocation failed")
}

pub(crate) struct Definitions(Vec<(&'static str, Datum)>);

impl Definitions {
    // Keep the original static source slices. Re-rendering a datum duplicates
    // the program and can allocate inside infallible number formatting.
    pub(crate) fn read() -> Result<Self> {
        let mut definitions = Vec::new();
        let limits = Limits::default();
        let token = crate::Cancellation::try_new()?;
        for mut source in [
            crate::stdlib::SOURCE,
            crate::stdlib::PORT_READER,
            crate::stdlib::FILES,
        ] {
            let budget = crate::resources::ResourceBudget::new(limits.resources)?;
            loop {
                let (next, consumed) =
                    crate::reader::read_port_one(source, &limits, Some(&budget), &token);
                let Some(form) = next? else { break };
                let (text, rest) = source.split_at(consumed);
                definitions.try_reserve(1).map_err(storage_error)?;
                definitions.push((text, form));
                source = rest;
            }
        }
        Ok(Self(definitions))
    }

    fn name(form: &Datum) -> &str {
        let Datum::List(parts, _) = form else {
            unreachable!()
        };
        match &parts[1] {
            Datum::Symbol(name) => name,
            Datum::List(signature, _) => match &signature[0] {
                Datum::Symbol(name) => name,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    }

    fn resolve(&self, selection: &LibrarySet, exports: Vec<&'static str>) -> Result<Bootstrap> {
        let mut result = Bootstrap {
            forms: Vec::new(),
            needed: NameTable::new(),
            exports,
        };
        let mut index = OrderedBindings::default();
        let mut pending = Vec::new();
        let io = selection.contains("io simple")
            || selection.contains("io ports")
            || selection.contains("r5rs");
        let records = selection.contains("records syntactic") || selection.contains("conditions");
        pending
            .try_reserve_exact(self.0.len())
            .map_err(storage_error)?;
        for (i, (_, form)) in self.0.iter().enumerate() {
            let name = Self::name(form);
            index.insert_owned(name, i)?;
            if result.exports(name)
                || (io && name.starts_with('%'))
                || (records && name == "record-constructor")
            {
                result.require(name)?;
                pending.push(i);
            }
        }
        let mut nodes = Vec::new();
        while let Some(i) = pending.pop() {
            nodes.try_reserve(1).map_err(storage_error)?;
            nodes.push(&self.0[i].1);
            while let Some(node) = nodes.pop() {
                match node {
                    Datum::Symbol(symbol) if result.require(symbol)? => {
                        if let Some(&i) = index.get(symbol.as_str()) {
                            // Each definition enters the pre-reserved work list at most once.
                            pending.push(i);
                        }
                    }
                    Datum::List(items, tail) => {
                        nodes
                            .try_reserve(items.len() + usize::from(tail.is_some()))
                            .map_err(storage_error)?;
                        nodes.extend(items);
                        nodes.extend(tail.as_deref());
                    }
                    Datum::Vector(items) => {
                        nodes.try_reserve(items.len()).map_err(storage_error)?;
                        nodes.extend(items);
                    }
                    _ => {}
                }
            }
        }
        result
            .forms
            .try_reserve_exact(self.0.len())
            .map_err(storage_error)?;
        for (text, form) in &self.0 {
            if result.needed.contains_key(Self::name(form)) {
                result.forms.push(*text);
            }
        }
        Ok(result)
    }
}

pub(crate) struct Bootstrap {
    pub forms: Vec<&'static str>,
    needed: NameTable<()>,
    exports: Vec<&'static str>,
}
impl Bootstrap {
    pub fn exports(&self, name: &str) -> bool {
        self.exports.binary_search(&name).is_ok()
    }
    pub fn needs(&self, name: &str) -> bool {
        self.exports(name) || self.needed.contains_key(name)
    }
    fn require(&mut self, name: &str) -> Result<bool> {
        if self.needed.contains_key(name) {
            return Ok(false);
        }
        self.needed.try_set(
            crate::source_name::copy_name_text(name)?,
            (),
            "Bootstrap dependency allocation failed",
        )?;
        Ok(true)
    }
}

#[cfg(feature = "test-support")]
pub struct BootstrapProbe(Definitions);
#[cfg(feature = "test-support")]
impl BootstrapProbe {
    pub fn prepare() -> Result<Self> {
        Definitions::read().map(Self)
    }
    pub fn resolve(&self, selection: &LibrarySet) -> Result<usize> {
        self.0
            .resolve(selection, selection.exports()?)
            .map(|b| b.forms.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_bootstrap_preserves_original_form_boundaries_and_order() {
        let defs = Definitions::read().unwrap();
        let mut actual = defs.0.iter();
        let mut names = alloc::collections::BTreeSet::new();
        for source in [
            crate::stdlib::SOURCE,
            crate::stdlib::PORT_READER,
            crate::stdlib::FILES,
        ] {
            for form in crate::read(source, &Limits::default()).unwrap() {
                let (text, definition) = actual.next().unwrap();
                assert_eq!(definition, &form);
                assert_eq!(crate::read(text, &Limits::default()).unwrap(), [form]);
                assert!(names.insert(Definitions::name(definition)));
            }
        }
        assert!(actual.next().is_none());
        assert!(!names.is_empty());
    }

    #[test]
    fn every_selected_library_resolves_each_declared_runtime_export() {
        for &(name, values, _) in crate::standard_libraries::STANDARD {
            let mut vm =
                crate::Vm::with_libraries(Limits::default(), LibrarySet::only(&[name]).unwrap())
                    .unwrap();
            let source = alloc::format!(
                "(import (rnrs base) (rnrs {name})) (list {})",
                values.join(" ")
            );
            vm.eval(&source)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
}
