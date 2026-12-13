use super::*;
use core::mem::size_of;

pub(crate) type BindingRegion = ScopeBindings<IdentifierBinding>;
type SharedRegion = triomphe::Arc<BindingRegion>;

pub(super) use crate::name_table::NameTable as ScopeBindings;
impl<V> ScopeBindings<V> {
    pub(super) fn insert(&mut self, name: String, value: V) -> Result<()> {
        self.insert_with_hint(name, value, 0)
    }
    pub(super) fn insert_with_hint(
        &mut self,
        name: String,
        value: V,
        expected: usize,
    ) -> Result<()> {
        self.try_set_with_hint(name, value, expected, "Cannot grow lexical binding table")
            .map(drop)
    }
}

/// A freshly created realm and a clone of an empty realm need no region table.
#[derive(Clone, Default)]
pub(super) struct BindingRegions(Option<triomphe::Arc<Vec<SharedRegion>>>);
impl core::ops::Deref for BindingRegions {
    type Target = [SharedRegion];
    fn deref(&self) -> &Self::Target {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}

fn reserve_record_entry(expansion: &Expansion, name: &str, rtd: &str, rcd: &str) -> Result<()> {
    let bytes = (name.len() as u64)
        .saturating_add(rtd.len() as u64)
        .saturating_add(rcd.len() as u64);
    expansion.reserve_binding_entry(bytes, size_of::<Node<String, (String, String)>>())
}

pub(super) fn reserve_region_entry(
    expansion: &Expansion,
    key: &str,
    value_len: usize,
) -> Result<()> {
    expansion.reserve_binding_entry(
        (key.len() as u64).saturating_add(value_len as u64),
        size_of::<(String, IdentifierBinding)>(),
    )
}

impl<T: AsRef<str>> ResolvedBinding<T> {
    pub(crate) fn text_len(&self) -> usize {
        match self {
            Self::Runtime(s) | Self::Standard(s) | Self::Syntax(s) | Self::Unbound(s) => {
                s.as_ref().len()
            }
            Self::Macro(_) => 0,
        }
    }
}

impl Realm {
    pub(super) fn import_record(
        &self,
        local: &str,
        binding: &crate::libraries::Binding,
        scope: &mut RecordScope,
        expansion: &Expansion,
    ) -> Result<()> {
        let (rtd, rcd) = match self.records.get(&binding.canonical) {
            Some((rtd, rcd)) => (rtd.as_str(), rcd.as_str()),
            None if binding.syntax && binding.canonical.starts_with('&') => {
                (binding.canonical.as_str(), "")
            }
            None => return Ok(()),
        };
        reserve_record_entry(expansion, local, rtd, rcd)?;
        scope.set(local, rtd, rcd, &expansion.cancellation)
    }

    pub(super) fn export_record(
        &mut self,
        name: &str,
        record: &(String, String),
        expansion: &Expansion,
    ) -> Result<()> {
        expansion.cancellation.check()?;
        if let Some(previous) = self.records.get(name) {
            if previous.0.len() == record.0.len() && previous.1.len() == record.1.len() {
                if let Some(budget) = &expansion.budget {
                    budget.work((record.0.len() as u64).saturating_add(record.1.len() as u64))?;
                }
                if previous == record {
                    return Ok(());
                }
            }
        }
        reserve_record_entry(expansion, name, &record.0, &record.1)?;
        let pair = (
            crate::syntax::identifier_text(&record.0)?,
            crate::syntax::identifier_text(&record.1)?,
        );
        if let Some(table) = Arc::get_mut(&mut self.records) {
            if let Some(previous) = table.get_mut(name) {
                expansion.cancellation.check()?;
                *previous = pair;
            } else {
                let entry = Node::new(crate::syntax::identifier_text(name)?, pair)?;
                expansion.cancellation.check()?;
                table.publish(entry);
            }
            return Ok(());
        }
        expansion.reserve_binding_entry(0, size_of::<RecordBindings>() + size_of::<usize>())?;
        let mut copy = RecordBindings::default();
        for (key, (rtd, rcd)) in self.records.iter() {
            if key == name {
                continue;
            }
            reserve_record_entry(expansion, key, rtd, rcd)?;
            copy.insert_owned(
                crate::syntax::identifier_text(key)?,
                (
                    crate::syntax::identifier_text(rtd)?,
                    crate::syntax::identifier_text(rcd)?,
                ),
            )?;
        }
        copy.publish(Node::new(crate::syntax::identifier_text(name)?, pair)?);
        let copy = Arc::try_new(copy)
            .map_err(|_| Error::allocation_failed("Cannot share realm record bindings"))?;
        expansion.cancellation.check()?;
        self.records = copy;
        Ok(())
    }

    pub(super) fn is_frozen(&self, name: &str) -> bool {
        self.frozen
            .as_ref()
            .is_some_and(|table| table.get(name).is_some())
    }

    pub(super) fn freeze_name(&mut self, name: &str, expansion: &Expansion) -> Result<()> {
        fn entry(name: &str, expansion: &Expansion) -> Result<Box<Node<String, ()>>> {
            expansion.reserve_binding_entry(name.len() as u64, size_of::<Node<String, ()>>())?;
            Node::new(crate::syntax::identifier_text(name)?, ())
        }

        expansion.cancellation.check()?;
        if self.is_frozen(name) {
            return Ok(());
        }
        let new_entry = entry(name, expansion)?;
        if let Some(table) = self.frozen.as_mut().and_then(triomphe::Arc::get_mut) {
            table.publish(new_entry);
            return Ok(());
        }

        expansion.reserve_binding_entry(
            0,
            size_of::<OrderedBindings<String, ()>>() + size_of::<usize>(),
        )?;
        let mut table = OrderedBindings::default();
        if let Some(shared) = &self.frozen {
            for (existing, ()) in shared.iter() {
                table.publish(entry(existing, expansion)?);
            }
        }
        table.publish(new_entry);
        self.frozen = Some(
            triomphe::Arc::try_new(table)
                .map_err(|_| Error::allocation_failed("Cannot share frozen bindings"))?,
        );
        Ok(())
    }

    fn mutable_region_table(
        &mut self,
        expansion: &Expansion,
        additional: usize,
    ) -> Result<&mut Vec<SharedRegion>> {
        expansion.cancellation.check()?;
        if self
            .binding_regions
            .0
            .as_mut()
            .and_then(triomphe::Arc::get_mut)
            .is_none()
        {
            let len = self.binding_regions.len();
            if let Some(budget) = &expansion.budget {
                let bytes = len
                    .saturating_mul(size_of::<SharedRegion>())
                    .saturating_add(size_of::<Vec<SharedRegion>>() + 2 * size_of::<usize>());
                budget.reserve(bytes as u64, 0, 0, (len as u64).saturating_add(1))?;
            }
            let mut copy = Vec::new();
            copy.try_reserve_exact(len.saturating_add(additional))
                .map_err(|_| Error::allocation_failed("Cannot copy binding regions"))?;
            for region in self.binding_regions.iter() {
                expansion.cancellation.check()?;
                copy.push(region.clone());
            }
            self.binding_regions.0 = Some(
                triomphe::Arc::try_new(copy)
                    .map_err(|_| Error::allocation_failed("Cannot share binding region table"))?,
            );
        }
        let table = self
            .binding_regions
            .0
            .as_mut()
            .and_then(triomphe::Arc::get_mut)
            .expect("private region table");
        table
            .try_reserve(additional)
            .map_err(|_| Error::allocation_failed("Cannot grow binding regions"))?;
        Ok(table)
    }

    pub(super) fn append_region(
        &mut self,
        region: BindingRegion,
        expansion: &Expansion,
    ) -> Result<usize> {
        expansion.reserve_binding_entry(
            0,
            size_of::<BindingRegion>() + 2 * size_of::<usize>() + size_of::<SharedRegion>(),
        )?;
        let region = triomphe::Arc::try_new(region)
            .map_err(|_| Error::allocation_failed("Cannot share binding region"))?;
        let table = self.mutable_region_table(expansion, 1)?;
        let index = table.len();
        table.push(region);
        Ok(index)
    }

    pub(super) fn set_region_binding(
        &mut self,
        index: usize,
        key: &str,
        binding: IdentifierBinding,
        expansion: &Expansion,
    ) -> Result<()> {
        expansion.cancellation.check()?;
        let region = &self.binding_regions[index];
        if region.get(key) == Some(&binding) {
            return Ok(());
        }
        reserve_region_entry(expansion, key, binding.text_len())?;
        let name = crate::syntax::identifier_text(key)?;
        if let Some(unique) = self
            .binding_regions
            .0
            .as_mut()
            .and_then(triomphe::Arc::get_mut)
            .and_then(|table| triomphe::Arc::get_mut(&mut table[index]))
        {
            return unique.insert(name, binding);
        }

        expansion.reserve_binding_entry(0, size_of::<BindingRegion>() + 2 * size_of::<usize>())?;
        let mut replacement = BindingRegion::default();
        let expected = self.binding_regions[index].len();
        for (old_key, old_binding) in self.binding_regions[index].iter() {
            reserve_region_entry(expansion, old_key, old_binding.text_len())?;
            if old_key != key {
                replacement.insert_with_hint(
                    crate::syntax::identifier_text(old_key)?,
                    crate::syntax::copy_binding(old_binding.map_name(String::as_str))?,
                    expected,
                )?;
            }
        }
        replacement.insert_with_hint(name, binding, expected)?;
        let replacement = triomphe::Arc::try_new(replacement)
            .map_err(|_| Error::allocation_failed("Cannot share binding region"))?;
        self.mutable_region_table(expansion, 0)?[index] = replacement;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::ResourceBudget;

    fn budgeted(bytes: u64, work: u64) -> Expansion {
        let mut expansion = Expansion::default();
        expansion.attach_budget(Some(
            ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
                work_units: work,
            })
            .unwrap(),
        ));
        expansion
    }

    #[test]
    fn frozen_copy_rejects_bytes_or_work_before_detaching() {
        let mut original = Realm::default();
        let large = "slot".repeat(16_384);
        original.freeze_name(&large, &Expansion::default()).unwrap();
        for (bytes, work) in [(4096, 1_000_000), (1_000_000, 4096)] {
            let mut copy = original.clone();
            let expansion = budgeted(bytes, work);
            copy.freeze_name(&large, &expansion).unwrap();
            assert!(
                matches!(copy.freeze_name("new", &expansion), Err(e) if e.kind == ErrorKind::Resource)
            );
            assert!(triomphe::Arc::ptr_eq(
                original.frozen.as_ref().unwrap(),
                copy.frozen.as_ref().unwrap()
            ));
            copy.freeze_name("new", &Expansion::default()).unwrap();
            assert!(!original.is_frozen("new"));
            assert!(copy.is_frozen("new"));
        }
    }

    #[test]
    fn binding_copy_only_charges_the_region_being_edited() {
        let mut original = Realm::default();
        let free = Expansion::default();
        let large = IdentifierBinding::Runtime("x".repeat(65_536));
        let a = original
            .append_region([("a".into(), large.clone())].into(), &free)
            .unwrap();
        let b = original
            .append_region([("b".into(), IdentifierBinding::Macro(1))].into(), &free)
            .unwrap();
        let mut copy = original.clone();
        let budget = budgeted(8192, 8192);
        copy.set_region_binding(b, "b", IdentifierBinding::Macro(2), &budget)
            .unwrap();
        assert!(triomphe::Arc::ptr_eq(
            &copy.binding_regions[a],
            &original.binding_regions[a]
        ));
        assert!(!triomphe::Arc::ptr_eq(
            &copy.binding_regions[b],
            &original.binding_regions[b]
        ));
        assert_eq!(
            original.binding_regions[b].get("b"),
            Some(&IdentifierBinding::Macro(1))
        );
        assert_eq!(
            copy.binding_regions[b].get("b"),
            Some(&IdentifierBinding::Macro(2))
        );
        copy.set_region_binding(a, "a", large, &budget).unwrap();
        assert!(
            matches!(copy.set_region_binding(a, "new", IdentifierBinding::Macro(3), &budget),
            Err(e) if e.kind == ErrorKind::Resource)
        );
        assert!(triomphe::Arc::ptr_eq(
            &copy.binding_regions[a],
            &original.binding_regions[a]
        ));
        copy.set_region_binding(a, "new", IdentifierBinding::Macro(3), &free)
            .unwrap();
        assert!(!original.binding_regions[a].contains_key("new"));
    }

    #[test]
    fn shared_region_changes_across_pages_keep_the_original_definition_bindings() {
        let free = Expansion::default();
        let mut region = BindingRegion::default();
        for i in (0..97).rev() {
            region
                .insert(alloc::format!("k{i:03}"), IdentifierBinding::Macro(i))
                .unwrap();
        }
        let mut original = Realm::default();
        let id = original.append_region(region, &free).unwrap();
        let mut other = original.clone();
        other
            .set_region_binding(
                id,
                "k032",
                IdentifierBinding::Runtime("new-slot".into()),
                &free,
            )
            .unwrap();
        other
            .set_region_binding(id, "k032a", IdentifierBinding::Macro(120), &free)
            .unwrap();
        assert_eq!(original.binding_regions[id].len(), 97);
        assert_eq!(
            original.binding_regions[id].get("k032"),
            Some(&IdentifierBinding::Macro(32))
        );
        assert_eq!(original.binding_regions[id].get("k032a"), None);
        assert_eq!(other.binding_regions[id].len(), 98);
        assert_eq!(
            other.binding_regions[id].get("k032"),
            Some(&IdentifierBinding::Runtime("new-slot".into()))
        );
        assert_eq!(
            other.binding_regions[id].get("k032a"),
            Some(&IdentifierBinding::Macro(120))
        );
        for i in [0, 31, 33, 64, 96] {
            let key = alloc::format!("k{i:03}");
            assert_eq!(
                original.binding_regions[id].get(&key),
                other.binding_regions[id].get(&key)
            );
        }
    }
    #[test]
    fn appending_to_a_wide_shared_table_rejects_the_copy_and_recovers() {
        let mut original = Realm::default();
        let free = Expansion::default();
        for _ in 0..1024 {
            original
                .append_region(BindingRegion::default(), &free)
                .unwrap();
        }
        for (bytes, work) in [(1024, 10_000), (100_000, 32)] {
            let mut copy = original.clone();
            assert!(
                matches!(copy.append_region(BindingRegion::default(), &budgeted(bytes, work)),
                Err(e) if e.kind == ErrorKind::Resource)
            );
            assert!(triomphe::Arc::ptr_eq(
                copy.binding_regions.0.as_ref().unwrap(),
                original.binding_regions.0.as_ref().unwrap()
            ));
            assert_eq!(
                copy.append_region(BindingRegion::default(), &free).unwrap(),
                1024
            );
            assert_eq!(original.binding_regions.len(), 1024);
        }
    }

    #[test]
    fn cancelled_compilation_keeps_region_and_frozen_membership() {
        let mut original = Realm::default();
        let free = Expansion::default();
        original.freeze_name("retained", &free).unwrap();
        original
            .append_region(BindingRegion::default(), &free)
            .unwrap();
        let mut copy = original.clone();
        let cancelled = Expansion::default();
        cancelled.cancellation.cancel();
        assert!(
            matches!(copy.freeze_name("new", &cancelled), Err(e) if e.kind == ErrorKind::Cancelled)
        );
        assert!(
            matches!(copy.set_region_binding(0, "new", IdentifierBinding::Macro(0), &cancelled), Err(e) if e.kind == ErrorKind::Cancelled)
        );
        assert!(triomphe::Arc::ptr_eq(
            original.frozen.as_ref().unwrap(),
            copy.frozen.as_ref().unwrap()
        ));
        assert!(triomphe::Arc::ptr_eq(
            original.binding_regions.0.as_ref().unwrap(),
            copy.binding_regions.0.as_ref().unwrap()
        ));
    }
}
