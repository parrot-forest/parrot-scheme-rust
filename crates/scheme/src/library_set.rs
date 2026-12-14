use crate::standard_libraries::STANDARD;
use crate::{Datum, Error, ErrorKind, Limits, Result};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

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

    pub fn names(&self) -> Vec<&'static str> {
        self.enabled_names().collect()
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

    pub(crate) fn exports(&self) -> BTreeSet<String> {
        crate::standard_libraries::STANDARD
            .iter()
            .filter(|entry| self.contains(entry.0))
            .flat_map(|entry| entry.1.iter().chain(entry.2))
            .map(|name| (*name).into())
            .collect()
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
        let exports = self.exports();
        let mut definitions = BTreeMap::new();
        let mut order = Vec::new();
        let io = self.contains("io simple") || self.contains("io ports") || self.contains("r5rs");
        for source in [
            crate::stdlib::SOURCE,
            crate::stdlib::PORT_READER,
            crate::stdlib::FILES,
        ] {
            for form in crate::read(source, &Limits::default())? {
                let Datum::List(parts, _) = &form else {
                    unreachable!()
                };
                let name = match &parts[1] {
                    Datum::Symbol(name) => name.clone(),
                    Datum::List(signature, _) => match &signature[0] {
                        Datum::Symbol(name) => name.clone(),
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                order.push(name.clone());
                definitions.insert(name, form);
            }
        }
        let mut needed = exports.clone();
        // Syntactic record constructors emit a private call to the procedural constructor.
        if self.contains("records syntactic") || self.contains("conditions") {
            needed.insert("record-constructor".into());
        }
        // Port primitives dispatch to private Scheme helpers by name, outside the source graph.
        if io {
            needed.extend(
                definitions
                    .keys()
                    .filter(|name| name.starts_with('%'))
                    .cloned(),
            );
        }
        let mut pending: Vec<_> = needed.iter().cloned().collect();
        while let Some(name) = pending.pop() {
            if let Some(form) = definitions.get(&name) {
                let mut nodes = alloc::vec![form];
                while let Some(node) = nodes.pop() {
                    match node {
                        Datum::Symbol(symbol) if needed.insert(symbol.clone()) => {
                            pending.push(symbol.clone())
                        }
                        Datum::List(items, tail) => {
                            nodes.extend(items);
                            nodes.extend(tail.as_deref());
                        }
                        Datum::Vector(items) => nodes.extend(items),
                        _ => {}
                    }
                }
            }
        }
        let mut forms = Vec::new();
        forms
            .try_reserve_exact(order.len())
            .map_err(|_| Error::allocation_failed("Bootstrap definition list allocation failed"))?;
        for name in order {
            if needed.contains(&name) {
                forms.push(definitions[&name].write());
            }
        }
        Ok(Bootstrap {
            forms,
            needed,
            exports,
        })
    }
}

pub(crate) struct Bootstrap {
    pub forms: Vec<String>,
    pub needed: BTreeSet<String>,
    pub exports: BTreeSet<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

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
