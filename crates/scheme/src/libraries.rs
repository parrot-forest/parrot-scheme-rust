mod imports;
pub(crate) use imports::Imports;
mod phases;
pub(crate) use phases::Phases;

use crate::{Datum, Error, ErrorKind, Result};
use alloc::{string::String, vec::Vec};
use core::{cell::Cell, fmt};
use num_bigint::BigInt;

#[derive(Default)]
pub(crate) struct ResolutionWork(Cell<usize>);
impl ResolutionWork {
    fn resolve(&self) -> Result<()> {
        if self.0.get() >= 10_000 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Library resolution work limit exceeded",
            ));
        }
        self.0.set(self.0.get() + 1);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub canonical: String,
    pub syntax: bool,
    pub phases: Phases,
}

impl Binding {
    pub(crate) fn try_copy(&self) -> Result<Self> {
        Ok(Self {
            canonical: crate::syntax::identifier_text(&self.canonical)?,
            syntax: self.syntax,
            phases: self.phases.clone(),
        })
    }
}
pub(crate) type SharedImports = triomphe::Arc<Imports>;

pub(crate) fn share_imports(imports: Imports) -> Result<SharedImports> {
    SharedImports::try_new(imports)
        .map_err(|_| Error::allocation_failed("Cannot retain import bindings"))
}
pub(crate) fn share_imports_retained(imports: &mut Imports) -> Result<SharedImports> {
    let mut shared = SharedImports::try_new(Imports::new())
        .map_err(|_| Error::allocation_failed("Cannot retain import bindings"))?;
    *triomphe::Arc::get_mut(&mut shared).expect("new import owner") = core::mem::take(imports);
    Ok(shared)
}

pub(crate) fn library_slot(name: &str) -> Option<usize> {
    name.strip_prefix("\0library:")?
        .split(':')
        .next()?
        .parse()
        .ok()
}
pub(crate) fn runs(spec: &Datum) -> Result<bool> {
    let xs = proper(spec)?;
    if !matches!(xs.first(), Some(Datum::Symbol(head)) if head == "for") {
        return Ok(true);
    }
    if xs.len() < 2 {
        return Err(error("Missing import set"));
    }
    let mut runs = false;
    for shift in &xs[2..] {
        let level = match symbol(shift).ok() {
            Some("run") => BigInt::from(0),
            Some("expand") => BigInt::from(1),
            _ => {
                let parts = proper(shift)?;
                if parts.len() != 2 || symbol(&parts[0])? != "meta" {
                    return Err(error("Invalid import phase"));
                }
                integer(&parts[1])?
            }
        };
        runs |= level == BigInt::from(0);
    }
    Ok(runs)
}
fn error(message: &str) -> Error {
    Error::try_message(ErrorKind::Library, message)
}
pub(crate) fn lookup_error(message: &str, name: &[&str]) -> Error {
    struct Name<'a>(&'a [&'a str]);
    impl fmt::Display for Name<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let mut components = self.0.iter();
            if let Some(first) = components.next() {
                f.write_str(first)?;
            }
            for component in components {
                f.write_str(", ")?;
                f.write_str(component)?;
            }
            Ok(())
        }
    }
    Error::try_formatted_message(
        ErrorKind::Library,
        format_args!("{message}: [{}]", Name(name)),
    )
}
fn symbol(d: &Datum) -> Result<&str> {
    if let Datum::Symbol(s) = d {
        Ok(s)
    } else {
        Err(error("Expected identifier"))
    }
}
fn proper(d: &Datum) -> Result<&[Datum]> {
    if let Datum::List(xs, None) = d {
        Ok(xs)
    } else {
        Err(error("Expected proper library syntax list"))
    }
}
fn integer(d: &Datum) -> Result<BigInt> {
    if let Datum::Number(n) = d {
        let integer = n
            .integer_ref()
            .map_err(|_| error("Expected exact version or phase integer"))?;
        crate::number::copy_integer(integer)
    } else {
        Err(error("Expected version or phase integer"))
    }
}
fn nonnegative(d: &Datum) -> Result<&BigInt> {
    let Datum::Number(number) = d else {
        return Err(error("Expected exact integer"));
    };
    let n = number
        .integer_ref()
        .map_err(|_| error("Expected exact integer"))?;
    if n.sign() == num_bigint::Sign::Minus {
        Err(error("Expected nonnegative version number"))
    } else {
        Ok(n)
    }
}
fn version_component(form: &Datum, actual: &BigInt, depth: usize) -> Result<bool> {
    if depth > 128 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Subversion constraint depth limit exceeded",
        ));
    }
    if !matches!(form, Datum::List(..)) {
        return Ok(nonnegative(form)? == actual);
    }
    let xs = proper(form)?;
    let Some(head) = xs.first() else {
        return Err(error("Empty subversion constraint"));
    };
    match symbol(head)? {
        ">=" | "<=" => {
            if xs.len() != 2 {
                return Err(error("Subversion comparison requires one integer"));
            }
            let bound = nonnegative(&xs[1])?;
            Ok(if symbol(head)? == ">=" {
                actual >= bound
            } else {
                actual <= bound
            })
        }
        "and" | "or" => {
            let and = symbol(head)? == "and";
            let mut answer = and;
            for x in &xs[1..] {
                let yes = version_component(x, actual, depth + 1)?;
                if and {
                    answer &= yes;
                } else {
                    answer |= yes;
                }
            }
            Ok(answer)
        }
        "not" => {
            if xs.len() != 2 {
                return Err(error("Subversion not requires one operand"));
            }
            Ok(!version_component(&xs[1], actual, depth + 1)?)
        }
        _ => Err(error("Invalid subversion reference")),
    }
}
pub(crate) fn version_matches(form: &Datum, version: &[BigInt], depth: usize) -> Result<bool> {
    if depth > 128 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Version constraint depth limit exceeded",
        ));
    }
    let xs = proper(form)?;
    if let Some(Datum::Symbol(op)) = xs.first() {
        match op.as_str() {
            "and" | "or" => {
                let and = op == "and";
                let mut answer = and;
                for x in &xs[1..] {
                    let yes = version_matches(x, version, depth + 1)?;
                    if and {
                        answer &= yes;
                    } else {
                        answer |= yes;
                    }
                }
                return Ok(answer);
            }
            "not" => {
                if xs.len() != 2 {
                    return Err(error("not version constraint requires one operand"));
                }
                return Ok(!version_matches(&xs[1], version, depth + 1)?);
            }
            _ => return Err(error("Invalid version reference")),
        }
    }
    let mut answer = xs.len() <= version.len();
    for (index, x) in xs.iter().enumerate() {
        let zero = BigInt::from(0);
        answer &= version_component(x, version.get(index).unwrap_or(&zero), depth + 1)?;
    }
    Ok(answer)
}
pub(crate) fn insert(out: &mut Imports, name: String, binding: Binding) -> Result<()> {
    if let Some(old) = out.get_mut(&name) {
        if old.canonical != binding.canonical || old.syntax != binding.syntax {
            return Err(error("Conflicting import bindings"));
        }
        old.phases = old.phases.union(&binding.phases)?;
    } else {
        out.try_insert(name, binding)?;
    }
    Ok(())
}
pub(crate) fn reference(form: &Datum) -> Result<Imports> {
    configured_reference(form, &crate::LibrarySet::default())
}

pub(crate) fn configured_reference(form: &Datum, selection: &crate::LibrarySet) -> Result<Imports> {
    let parts = proper(form)?;
    let (names, version) = match parts.split_last() {
        Some((form @ Datum::List(..), names)) => (names, Some(form)),
        _ => (parts, None),
    };
    if names.is_empty() {
        return Err(error(if parts.is_empty() {
            "Empty library name"
        } else {
            "Library name requires an identifier"
        }));
    }
    let mut components = Vec::new();
    components
        .try_reserve_exact(names.len())
        .map_err(|_| Error::allocation_failed("Cannot retain standard library name components"))?;
    for name in names {
        components.push(symbol(name)?);
    }
    standard_imports(&components, version, selection)
}

pub(crate) fn standard_imports(
    names: &[&str],
    version: Option<&Datum>,
    selection: &crate::LibrarySet,
) -> Result<Imports> {
    let mut out = Imports::new();
    standard_imports_into(names, version, selection, &mut out)?;
    Ok(out)
}

// Runtime report environments retain the caller-owned partial table on failure.
pub(crate) fn standard_imports_into(
    names: &[&str],
    version: Option<&Datum>,
    selection: &crate::LibrarySet,
    out: &mut Imports,
) -> Result<()> {
    let selected_name = match names {
        ["rnrs"] => None,
        ["rnrs", suffix @ ..] => Some(
            crate::standard_libraries::STANDARD
                .iter()
                .find(|(library, _, _)| library.split(' ').eq(suffix.iter().copied()))
                .ok_or_else(|| lookup_error("No matching library", names))?
                .0,
        ),
        _ => return Err(lookup_error("No matching library", names)),
    };
    if let Some(version) = version {
        if !version_matches(version, &[BigInt::from(6)], 0)? {
            return Err(lookup_error("No matching standard library version", names));
        }
    }
    let included = |library: &str| match selected_name {
        Some(name) => library == name,
        None => !matches!(
            library,
            "r5rs" | "eval" | "mutable-pairs" | "mutable-strings"
        ),
    };
    let libraries = crate::standard_libraries::STANDARD
        .iter()
        .filter(|(name, _, _)| included(name));
    if !selection.is_full()
        && libraries
            .clone()
            .any(|(name, _, _)| !selection.contains(name))
    {
        return Err(Error::try_message(
            ErrorKind::Library,
            "Standard library is disabled by VM configuration",
        ));
    }
    let composite = selected_name.is_none();
    for &(library, values, syntax) in libraries {
        for (is_syntax, names) in [(false, values), (true, syntax)] {
            for &name in names {
                let phases = if composite || (library == "base" && name == "set!") {
                    Phases::RunExpand
                } else if library == "base"
                    && matches!(name, "syntax-rules" | "identifier-syntax" | "..." | "_")
                {
                    Phases::Expand
                } else {
                    Phases::Run
                };
                insert(
                    out,
                    crate::syntax::identifier_text(name)?,
                    Binding {
                        canonical: crate::syntax::identifier_text(name)?,
                        syntax: is_syntax,
                        phases,
                    },
                )?;
            }
        }
    }
    Ok(())
}
pub(crate) fn import_set(
    form: &Datum,
    depth: usize,
    cancellation: &crate::Cancellation,
) -> Result<Imports> {
    import_set_with_resources(
        form,
        depth,
        &mut reference,
        None,
        cancellation,
        &ResolutionWork::default(),
    )
}
pub(crate) fn import_set_with_resources(
    form: &Datum,
    depth: usize,
    reference: &mut impl FnMut(&Datum) -> Result<Imports>,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: &crate::Cancellation,
    work: &ResolutionWork,
) -> Result<Imports> {
    import_set_inner(form, depth, reference, budget, cancellation, work, true)
}
fn import_set_inner(
    form: &Datum,
    depth: usize,
    reference: &mut impl FnMut(&Datum) -> Result<Imports>,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: &crate::Cancellation,
    work: &ResolutionWork,
    allow_phase: bool,
) -> Result<Imports> {
    cancellation.check()?;
    if let Some(budget) = budget {
        budget.work(1)?;
    }
    if depth > 128 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Library resolution work limit exceeded",
        ));
    }
    let is_phase = matches!(form, Datum::List(xs, None)
        if matches!(xs.first(), Some(Datum::Symbol(head)) if head == "for"));
    if !(is_phase && allow_phase && depth == 0) {
        work.resolve()?;
    }
    let xs = proper(form)?;
    let Some(head) = xs.first().and_then(|d| {
        if let Datum::Symbol(s) = d {
            Some(s.as_str())
        } else {
            None
        }
    }) else {
        return Err(error("Invalid import set"));
    };
    if head == "for" && (!allow_phase || depth != 0) {
        return Err(error("Import phase wrapper must be outermost"));
    }
    if head == "library" {
        if xs.len() != 2 {
            return Err(error("Invalid explicit library wrapper"));
        }
        return reference(&xs[1]);
    }
    if !matches!(head, "only" | "except" | "prefix" | "rename" | "for") {
        return reference(form);
    }
    if xs.len() < 2 {
        return Err(error("Missing import set"));
    }
    let inner_depth = if head == "for" { depth } else { depth + 1 };
    let mut original = import_set_inner(
        &xs[1],
        inner_depth,
        reference,
        budget,
        cancellation,
        work,
        false,
    )?;
    match head {
        "prefix" => {
            if xs.len() != 3 {
                return Err(error("Invalid import prefix"));
            }
            let prefix = symbol(&xs[2])?;
            let prefix_units = prefix.encode_utf16().count() as u64;
            let mut allocation = 0u64;
            let mut work = 0u64;
            for name in original.keys() {
                cancellation.check()?;
                let units = prefix_units
                    .checked_add(name.encode_utf16().count() as u64)
                    .ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Import name shape overflow")
                    })?;
                allocation = allocation
                    .checked_add(
                        units
                            .checked_mul(2)
                            .and_then(|n| n.checked_add(128))
                            .ok_or_else(|| {
                                Error::try_message(
                                    ErrorKind::Resource,
                                    "Import allocation shape overflow",
                                )
                            })?,
                    )
                    .ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Import allocation shape overflow")
                    })?;
                work = work.checked_add(units).ok_or_else(|| {
                    Error::try_message(ErrorKind::Resource, "Import work shape overflow")
                })?;
            }
            if let Some(budget) = budget {
                budget.reserve(allocation, 0, 0, work)?;
            }
            let mut out = Imports::new();
            for (name, binding) in original {
                let mut prefixed = String::new();
                prefixed
                    .try_reserve_exact(prefix.len().saturating_add(name.len()))
                    .map_err(|_| {
                        Error::allocation_failed("Cannot allocate prefixed import name")
                    })?;
                prefixed.push_str(prefix);
                prefixed.push_str(&name);
                out.try_insert(prefixed, binding)?;
            }
            Ok(out)
        }
        "only" | "except" => {
            let mut seen = Vec::new();
            seen.try_reserve_exact(xs.len() - 2)
                .map_err(|_| Error::allocation_failed("Cannot retain selected imports"))?;
            for name in &xs[2..] {
                let name = symbol(name)?;
                if !original.contains_key(name) {
                    return Err(error("Unknown import identifier"));
                }
                seen.push(name);
            }
            seen.sort_unstable();
            original
                .retain(|name, _| seen.binary_search(&name.as_str()).is_ok() == (head == "only"));
            Ok(original)
        }
        "rename" => {
            let mut seen = Vec::new();
            let mut renames = Vec::new();
            seen.try_reserve_exact(xs.len() - 2)
                .map_err(|_| Error::allocation_failed("Cannot retain rename sources"))?;
            renames
                .try_reserve_exact(xs.len() - 2)
                .map_err(|_| Error::allocation_failed("Cannot retain rename targets"))?;
            for rename in &xs[2..] {
                let pair = proper(rename)?;
                if pair.len() != 2 {
                    return Err(error("Invalid import rename"));
                }
                let from = symbol(&pair[0])?;
                let to = symbol(&pair[1])?;
                let binding = original
                    .get(from)
                    .ok_or_else(|| error("Unknown renamed import"))?;
                seen.push(from);
                renames.push((crate::syntax::identifier_text(to)?, binding.try_copy()?));
            }
            seen.sort_unstable();
            original.retain(|name, _| seen.binary_search(&name.as_str()).is_err());
            let mut out = Imports::new();
            for (to, binding) in renames {
                if out.try_insert(to, binding)?.is_some() {
                    return Err(error("Repeated rename target"));
                }
            }
            for (name, binding) in out {
                if original.try_insert(name, binding)?.is_some() {
                    return Err(error("Conflicting rename target"));
                }
            }
            Ok(original)
        }
        "for" => {
            if let Some(budget) = budget {
                let phases = (xs.len() - 2) as u64;
                budget.reserve(
                    phases.checked_mul(64).ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Phase allocation overflow")
                    })?,
                    0,
                    0,
                    phases,
                )?;
            }
            let mut levels = Vec::new();
            levels
                .try_reserve_exact(xs.len() - 2)
                .map_err(|_| Error::allocation_failed("Cannot allocate import phase shifts"))?;
            for phase in &xs[2..] {
                cancellation.check()?;
                let shift = match phase {
                    Datum::Symbol(s) if s == "run" => BigInt::from(0),
                    Datum::Symbol(s) if s == "expand" => BigInt::from(1),
                    _ => {
                        let parts = proper(phase)?;
                        if parts.len() != 2 || symbol(&parts[0])? != "meta" {
                            return Err(error("Invalid import phase"));
                        }
                        integer(&parts[1])?
                    }
                };
                levels.push(shift);
            }
            let shifts = Phases::from_levels(levels)?;
            let mut allocation = 0u64;
            let mut work = 0u64;
            let shift_bits = shifts
                .as_slice()
                .iter()
                .map(BigInt::bits)
                .max()
                .unwrap_or(0);
            for binding in original.values() {
                for phase in binding.phases.as_slice() {
                    cancellation.check()?;
                    let bytes = phase
                        .bits()
                        .max(shift_bits)
                        .checked_add(8)
                        .map(|n| n / 8)
                        .and_then(|n| n.checked_add(72))
                        .and_then(|n| n.checked_mul(shifts.as_slice().len() as u64))
                        .ok_or_else(|| {
                            Error::try_message(
                                ErrorKind::Resource,
                                "Phase allocation shape overflow",
                            )
                        })?;
                    allocation = allocation.checked_add(bytes).ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Phase allocation shape overflow")
                    })?;
                    work = work
                        .checked_add(shifts.as_slice().len() as u64)
                        .ok_or_else(|| {
                            Error::try_message(ErrorKind::Resource, "Phase work shape overflow")
                        })?;
                }
            }
            if let Some(budget) = budget {
                budget.reserve(allocation, 0, 0, work)?;
            }
            for binding in original.values_mut() {
                cancellation.check()?;
                binding.phases = binding.phases.shifted(&shifts, cancellation)?;
            }
            Ok(original)
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod resolution_limit_tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn each_resolution_allows_ten_thousand_import_sets() {
        let work = ResolutionWork::default();
        for _ in 0..10_000 {
            work.resolve().unwrap();
        }
        assert_eq!(work.resolve().unwrap_err().kind, ErrorKind::Restriction);
        ResolutionWork::default().resolve().unwrap();
    }

    #[test]
    fn phase_wrapper_does_not_charge_an_additional_import_set() {
        let work = ResolutionWork::default();
        for _ in 0..9999 {
            work.resolve().unwrap();
        }
        let token = crate::Cancellation::default();
        let form = Datum::list(vec![
            Datum::symbol("for"),
            Datum::list(vec![Datum::symbol("empty")]),
            Datum::symbol("run"),
        ]);
        assert!(
            import_set_with_resources(&form, 0, &mut |_| Ok(Imports::new()), None, &token, &work,)
                .unwrap()
                .is_empty()
        );
        assert_eq!(work.resolve().unwrap_err().kind, ErrorKind::Restriction);
    }

    #[test]
    fn cancellation_precedes_resolution_work_and_does_not_consume_it() {
        let work = ResolutionWork::default();
        let token = crate::Cancellation::default();
        token.cancel();
        let form = Datum::list(vec![Datum::symbol("empty")]);
        let error = import_set_with_resources(
            &form,
            0,
            &mut |_| panic!("cancelled import invoked resolver"),
            None,
            &token,
            &work,
        )
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(work.0.get(), 0);
    }
}

#[cfg(test)]
mod composite_tests {
    use super::*;
    use alloc::collections::BTreeSet;

    fn bindings(name: &str) -> Imports {
        let source = alloc::format!("(rnrs {name} (6))");
        let forms = crate::read(&source, &crate::Limits::default()).unwrap();
        reference(&forms[0]).unwrap()
    }

    #[test]
    fn exports_exact_component_bindings_at_run_and_expand() {
        let composite = bindings("");
        let phases = [BigInt::ZERO, BigInt::ONE];
        let mut names = BTreeSet::new();
        for library in [
            "base",
            "unicode",
            "bytevectors",
            "lists",
            "sorting",
            "control",
            "records syntactic",
            "records procedural",
            "records inspection",
            "exceptions",
            "conditions",
            "io ports",
            "io simple",
            "files",
            "programs",
            "arithmetic fixnums",
            "arithmetic flonums",
            "arithmetic bitwise",
            "syntax-case",
            "hashtables",
            "enums",
        ] {
            let component = bindings(library);
            assert!(!component.is_empty(), "{library}");
            for (name, binding) in component {
                let exported = &composite[&name];
                assert_eq!(exported.canonical, binding.canonical, "{library} {name}");
                assert_eq!(exported.syntax, binding.syntax, "{library} {name}");
                assert_eq!(exported.phases.as_slice(), phases, "{library} {name}");
                names.insert(name);
            }
        }
        assert_eq!(names, composite.keys().cloned().collect());
        for excluded in [
            "eval",
            "set-car!",
            "string-set!",
            "scheme-report-environment",
        ] {
            assert!(!composite.contains_key(excluded), "{excluded}");
        }
    }
}
