use super::Expansion;
use crate::{
    Cancellation, Error, Result,
    env_bindings::{Node, OrderedBindings},
    syntax::identifier_text,
};
use alloc::{string::String, vec::Vec};
use triomphe::Arc;

type Descriptors = (String, String);
type Bindings = OrderedBindings<String, Descriptors>;

#[derive(Clone, Debug, Default)]
pub(super) struct RecordScope(Option<Arc<Bindings>>);

impl RecordScope {
    // Retirement owns this scope and may only dismantle a unique backing table.
    pub(super) fn retire_one(&mut self) -> bool {
        if let Some(table) = self.0.as_mut().and_then(Arc::get_mut) {
            if table.pop_first().is_some() {
                return false;
            }
        }
        self.0 = None;
        true
    }

    pub(super) fn get(&self, name: &str) -> Option<&Descriptors> {
        self.0.as_ref()?.get(name)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &Descriptors)> {
        self.0.iter().flat_map(|table| table.iter())
    }

    pub(super) fn set(
        &mut self,
        name: &str,
        rtd: &str,
        rcd: &str,
        cancel: &Cancellation,
    ) -> Result<()> {
        cancel.check()?;
        if self.get(name).is_some_and(|p| p.0 == rtd && p.1 == rcd) {
            return Ok(());
        }
        let pair = (identifier_text(rtd)?, identifier_text(rcd)?);
        if let Some(table) = self.0.as_mut().and_then(Arc::get_mut) {
            if let Some(value) = table.get_mut(name) {
                *value = pair;
            } else {
                table.insert_owned(identifier_text(name)?, pair)?;
            }
            return Ok(());
        }
        let mut next = Bindings::default();
        for (old, (old_rtd, old_rcd)) in self.iter() {
            cancel.check()?;
            if old != name {
                next.insert_owned(
                    identifier_text(old)?,
                    (identifier_text(old_rtd)?, identifier_text(old_rcd)?),
                )?;
            }
        }
        next.publish(Node::new(identifier_text(name)?, pair)?);
        self.0 = Some(
            Arc::try_new(next)
                .map_err(|_| Error::allocation_failed("Cannot share record scope"))?,
        );
        Ok(())
    }

    pub(super) fn include_conditions(&mut self, expansion: &Expansion) -> Result<()> {
        for def in crate::conditions::DEFINITIONS {
            if self.get(def.name).is_none() {
                self.set(def.name, def.name, "", &expansion.cancellation)?;
            }
        }
        Ok(())
    }

    pub(super) fn snapshot(scopes: &[Self]) -> Result<Vec<Self>> {
        let mut out = Vec::new();
        out.try_reserve_exact(scopes.len())
            .map_err(|_| Error::allocation_failed("Cannot retain record scopes"))?;
        out.extend_from_slice(scopes);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readonly_conditions_reuse_storage_and_record_updates_preserve_old_bindings() {
        let expansion = Expansion::default();
        let mut scope = RecordScope::default();
        scope.include_conditions(&expansion).unwrap();
        scope
            .set("point", "point-rtd", "point-rcd", &expansion.cancellation)
            .unwrap();
        let mut next = scope.clone();
        next.include_conditions(&expansion).unwrap();
        next.set("point", "point-rtd", "point-rcd", &expansion.cancellation)
            .unwrap();
        assert!(Arc::ptr_eq(
            scope.0.as_ref().unwrap(),
            next.0.as_ref().unwrap()
        ));
        next.set("point", "other-rtd", "", &expansion.cancellation)
            .unwrap();
        assert_eq!(scope.get("point").unwrap().0, "point-rtd");
        assert_eq!(next.get("point").unwrap().0, "other-rtd");
        assert_eq!(scope.get("&warning"), next.get("&warning"));
    }
}
