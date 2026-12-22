use super::*;
use crate::libraries::{self, Binding, Imports};
use num_bigint::BigInt;

#[derive(Clone)]
pub(super) struct Library {
    declaration: triomphe::Arc<Declaration>,
    loaded: Option<crate::libraries::SharedImports>,
}
struct Declaration {
    native: bool,
    name: Vec<String>,
    version: Vec<BigInt>,
    exports: Vec<ExportName>,
    body: Vec<RuntimeDatum>,
    body_syntax: Vec<Datum>,
}
struct ExportName {
    local: String,
    renamed: Option<String>,
}

impl ExportName {
    fn append(exports: &mut Vec<Self>, local: &str, renamed: Option<&str>) -> Result<()> {
        exports
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot retain library exports"))?;
        exports.push(Self {
            local: crate::syntax::identifier_text(local)?,
            renamed: renamed.map(crate::syntax::identifier_text).transpose()?,
        });
        Ok(())
    }

    fn external(&self) -> &str {
        self.renamed.as_deref().unwrap_or(&self.local)
    }
}

fn library_error(message: &str) -> Error {
    Error::try_message(ErrorKind::Library, message)
}

fn proper(d: &RuntimeDatum) -> Result<&[RuntimeDatum]> {
    if let RuntimeDatum::List(xs, None) = d {
        Ok(xs)
    } else {
        Err(library_error("Expected proper library form"))
    }
}
fn name(d: &RuntimeDatum) -> Result<&str> {
    if let RuntimeDatum::Symbol(s) = d {
        Ok(s)
    } else {
        Err(library_error("Expected library identifier"))
    }
}
fn parts(d: &RuntimeDatum) -> Result<(Vec<&str>, Option<&RuntimeDatum>)> {
    let mut xs = proper(d)?;
    let version = if matches!(xs.last(), Some(RuntimeDatum::List(..))) {
        let v = xs.last();
        xs = &xs[..xs.len() - 1];
        v
    } else {
        None
    };
    if xs.is_empty() {
        return Err(library_error("Empty library name"));
    }
    let mut names = Vec::new();
    names
        .try_reserve_exact(xs.len())
        .map_err(|_| Error::allocation_failed("Cannot retain library name components"))?;
    for item in xs {
        names.push(name(item)?);
    }
    Ok((names, version))
}
impl Realm {
    fn select_library(
        &self,
        name: &[&str],
        version: Option<&RuntimeDatum>,
    ) -> Result<Option<usize>> {
        let mut best: Option<usize> = None;
        for (index, library) in self.libraries.iter().enumerate() {
            let declaration = &library.declaration;
            if declaration.name != name {
                continue;
            }
            if let Some(constraint) = version {
                if !libraries::version_matches(constraint, &declaration.version, 0)? {
                    if declaration.native {
                        return Err(libraries::lookup_error(
                            "No matching native library version",
                            name,
                        ));
                    }
                    continue;
                }
            }
            if best.is_none_or(|old| declaration.version > self.libraries[old].declaration.version)
            {
                best = Some(index);
            }
        }
        Ok(best)
    }

    pub(crate) fn initialized_environment(
        &self,
        specs: &[RuntimeDatum],
        vm: &crate::Vm,
    ) -> Result<Option<crate::libraries::SharedImports>> {
        let [RuntimeDatum::List(items, None)] = specs else {
            return Ok(None);
        };
        let Some(RuntimeDatum::Symbol(head)) = items.first() else {
            return Ok(None);
        };
        if matches!(
            head.as_str(),
            "rnrs" | "library" | "for" | "only" | "except" | "rename" | "prefix"
        ) || !items
            .iter()
            .all(|item| matches!(item, RuntimeDatum::Symbol(_)))
        {
            return Ok(None);
        }
        let (name, version) = parts(&specs[0])?;
        vm.charge_work(1)?;
        let Some(index) = self.select_library(&name, version)? else {
            return Ok(None);
        };
        if !vm.library_initialized(index) {
            return Ok(None);
        }
        let Some(exports) = &self.libraries[index].loaded else {
            return Ok(None);
        };
        if exports.len() > vm.limits.syntax_nodes {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Import binding limit exceeded",
            ));
        }
        Ok(Some(exports.clone()))
    }

    fn mutable_libraries(&mut self, expansion: &Expansion) -> Result<&mut Vec<Library>> {
        expansion.cancellation.check()?;
        if !self.libraries.is_unique() {
            let len = self.libraries.len();
            if let Some(budget) = &expansion.budget {
                let bytes = len
                    .saturating_mul(core::mem::size_of::<Library>())
                    .saturating_add(
                        core::mem::size_of::<Vec<Library>>() + 2 * core::mem::size_of::<usize>(),
                    );
                budget.reserve(bytes as u64, 0, 0, (len as u64).saturating_add(1))?;
            }
            let mut copy = Vec::new();
            copy.try_reserve_exact(len)
                .map_err(|_| Error::allocation_failed("Cannot copy library table"))?;
            for item in self.libraries.iter() {
                expansion.cancellation.check()?;
                copy.push(item.clone());
            }
            self.libraries = triomphe::Arc::try_new(copy)
                .map_err(|_| Error::allocation_failed("Cannot share library table"))?;
        }
        Ok(triomphe::Arc::get_mut(&mut self.libraries).expect("private library table"))
    }
    pub(super) async fn add_native_libraries(
        &mut self,
        native: &[crate::NativeLibrary],
        expansion: &Expansion,
        steps: core::num::NonZeroUsize,
    ) -> Result<()> {
        use core::fmt::Write;

        let mut slice = CompileSlice::new(steps);
        let mut index = 0usize;
        for library in native {
            slice.step(&expansion.cancellation).await?;
            let mut loaded = Imports::new();
            for (name, _) in library.declarations() {
                slice.step(&expansion.cancellation).await?;
                let mut canonical = String::new();
                let digits = index.checked_ilog10().unwrap_or(0) as usize + 1;
                canonical
                    .try_reserve_exact("\0native:".len() + digits)
                    .map_err(|_| Error::allocation_failed("Cannot allocate native binding slot"))?;
                write!(canonical, "\0native:{index}").expect("reserved decimal native slot");
                index += 1;
                self.freeze_name(&canonical, expansion)?;
                loaded.try_insert(
                    crate::syntax::identifier_text(name)?,
                    Binding {
                        canonical,
                        syntax: false,
                        phases: libraries::Phases::Run,
                    },
                )?;
            }
            let parts = library.name().split(' ');
            let mut name = Vec::new();
            name.try_reserve_exact(parts.clone().count())
                .map_err(|_| Error::allocation_failed("Cannot retain library name"))?;
            for component in parts {
                slice.step(&expansion.cancellation).await?;
                name.push(crate::syntax::identifier_text(component)?);
            }
            let mut version = Vec::new();
            version
                .try_reserve_exact(library.version().len())
                .map_err(|_| Error::allocation_failed("Cannot retain native library version"))?;
            for &part in library.version() {
                slice.step(&expansion.cancellation).await?;
                version.push(BigInt::from(part));
            }
            let libraries = self.mutable_libraries(expansion)?;
            libraries
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Cannot extend library table"))?;
            libraries.push(Library {
                declaration: triomphe::Arc::try_new(Declaration {
                    native: true,
                    name,
                    version,
                    exports: Vec::new(),
                    body: Vec::new(),
                    body_syntax: Vec::new(),
                })
                .map_err(|_| Error::allocation_failed("Cannot share library declaration"))?,
                loaded: Some(
                    triomphe::Arc::try_new(loaded)
                        .map_err(|_| Error::allocation_failed("Cannot share library exports"))?,
                ),
            });
        }
        Ok(())
    }
    pub(super) async fn add_libraries(
        &mut self,
        nodes: &[crate::LocatedDatum],
        expansion: &Expansion,
        steps: core::num::NonZeroUsize,
    ) -> Result<Vec<RuntimeDatum>> {
        expansion.cancellation.check()?;
        let mut slice = CompileSlice::new(steps);
        let mut program = Vec::new();
        for node in nodes {
            slice.step(&expansion.cancellation).await?;
            let form = &node.value;
            let xs = match form {
                RuntimeDatum::List(xs, None) if matches!(xs.first(), Some(RuntimeDatum::Symbol(s)) if s == "library") => {
                    if expansion
                        .security
                        .as_deref()
                        .is_some_and(|p| !p.allow_user_libraries)
                    {
                        return Err(crate::security::security_error(
                            "security:library-denied: user libraries are disabled by security policy",
                        ));
                    }
                    xs
                }
                _ => {
                    program
                        .try_reserve(1)
                        .map_err(|_| Error::allocation_failed("Cannot retain program forms"))?;
                    program.push(slice.copy_input(form, &expansion.cancellation).await?);
                    continue;
                }
            };
            if xs.len() < 4 {
                return Err(library_error("Library needs name, exports and imports"));
            }
            let (library_name, version) = parts(&xs[1])?;
            if library_name.first().copied() == Some("rnrs") {
                return Err(library_error("Reserved standard library namespace"));
            }
            let parts = version.map(proper).transpose()?.unwrap_or_default();
            let mut version = Vec::new();
            version
                .try_reserve_exact(parts.len())
                .map_err(|_| Error::allocation_failed("Cannot retain library version"))?;
            let mut negative = false;
            for part in parts {
                slice.step(&expansion.cancellation).await?;
                let RuntimeDatum::Number(number) = part else {
                    return Err(library_error("Invalid library version"));
                };
                let n = number.as_integer().map_err(|e| {
                    if e.kind == ErrorKind::Type {
                        library_error("Invalid library version")
                    } else {
                        e
                    }
                })?;
                negative |= n.sign() == num_bigint::Sign::Minus;
                version.push(n);
            }
            if negative {
                return Err(library_error("Negative library version"));
            }
            for library in self.libraries.iter() {
                slice.step(&expansion.cancellation).await?;
                if library.declaration.name == library_name
                    && (library.declaration.native || library.declaration.version == version)
                {
                    return Err(library_error("Duplicate library identity"));
                }
            }
            let exports = proper(&xs[2])?;
            if exports.first().map(name).transpose()? != Some("export") {
                return Err(library_error("Missing export declaration"));
            }
            let mut bindings = Vec::new();
            for export in &exports[1..] {
                slice.step(&expansion.cancellation).await?;
                if let RuntimeDatum::Symbol(local) = export {
                    ExportName::append(&mut bindings, local, None)?;
                    continue;
                }
                let aliases = proper(export)?;
                if aliases.first().map(name).transpose()? != Some("rename") {
                    return Err(library_error("Invalid export form"));
                }
                for alias in &aliases[1..] {
                    slice.step(&expansion.cancellation).await?;
                    let [local, external] = proper(alias)? else {
                        return Err(library_error("Invalid export rename"));
                    };
                    ExportName::append(&mut bindings, name(local)?, Some(name(external)?))?;
                }
            }
            if proper(&xs[3])?.first().map(name).transpose()? != Some("import") {
                return Err(library_error("Missing library import declaration"));
            }
            if self.declaration_count >= 1024 {
                return Err(library_error("Library declaration limit exceeded"));
            }
            let mut owned_name = Vec::new();
            owned_name
                .try_reserve_exact(library_name.len())
                .map_err(|_| Error::allocation_failed("Cannot retain library name"))?;
            for component in library_name {
                slice.step(&expansion.cancellation).await?;
                owned_name.push(crate::syntax::identifier_text(component)?);
            }
            let mut body = Vec::new();
            body.try_reserve_exact(xs.len() - 3)
                .map_err(|_| Error::allocation_failed("Cannot retain library body"))?;
            for datum in &xs[3..] {
                slice.step(&expansion.cancellation).await?;
                body.push(slice.copy_input(datum, &expansion.cancellation).await?);
            }
            let mut body_syntax = Vec::new();
            body_syntax
                .try_reserve_exact(body.len())
                .map_err(|_| Error::allocation_failed("Cannot retain located library body"))?;
            for (i, datum) in body.iter().enumerate() {
                slice.step(&expansion.cancellation).await?;
                let child = node.children.get(i + 3);
                body_syntax.push(
                    input_syntax::convert(
                        child.map_or(datum, |location| &location.value),
                        child,
                        &mut slice,
                        &expansion.cancellation,
                    )
                    .await?,
                );
            }
            let libraries = self.mutable_libraries(expansion)?;
            libraries
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Cannot extend library table"))?;
            libraries.push(Library {
                declaration: triomphe::Arc::try_new(Declaration {
                    native: false,
                    name: owned_name,
                    version,
                    exports: bindings,
                    body,
                    body_syntax,
                })
                .map_err(|_| Error::allocation_failed("Cannot share library declaration"))?,
                loaded: None,
            });
            self.declaration_count += 1;
        }
        Ok(program)
    }
}

// Every import-set wrapper places its nested set at index 1. The resolver
// supplies the actual referenced datum, including for an explicit (library ...).
fn reference_span<'a>(
    mut spec: &RuntimeDatum,
    reference: &RuntimeDatum,
    mut syntax: &'a Datum,
) -> Option<&'a crate::SourceSpan> {
    while !core::ptr::eq(spec, reference) {
        let (RuntimeDatum::List(values, None), Datum::List(nodes, None, _)) = (spec, syntax) else {
            return None;
        };
        spec = values.get(1)?;
        syntax = nodes.get(1)?;
    }
    syntax.source()
}

impl Compiler<'_> {
    pub(super) fn resolve_import_forms(
        &mut self,
        forms: &[RuntimeDatum],
        syntax: &[Datum],
        initializer: usize,
        work: &libraries::ResolutionWork,
    ) -> Result<Option<Imports>> {
        let mut imports = Imports::new();
        let mut explicit = false;
        for (form_index, form) in forms.iter().enumerate() {
            if let RuntimeDatum::List(xs, None) = form {
                if !matches!(xs.first(),Some(RuntimeDatum::Symbol(s)) if s=="import") {
                    continue;
                }
                explicit = true;
                for (index, spec) in xs.iter().enumerate().skip(1) {
                    let mut units = BTreeSet::new();
                    let budget = self.expansion.budget.clone();
                    let cancellation = self.expansion.cancellation.clone();
                    let next = libraries::import_set_with_resources(
                        spec,
                        0,
                        &mut |reference| {
                            let (bindings, unit) =
                                self.resolve_library(reference, work)
                                    .map_err(|mut failure| {
                                        if failure.span.is_none()
                                            && !failure.diagnostic_allocation_failed
                                        {
                                            if let Some(Datum::List(nodes, None, _)) =
                                                syntax.get(form_index)
                                            {
                                                if let Some(span) =
                                                    nodes.get(index).and_then(|node| {
                                                        reference_span(spec, reference, node)
                                                    })
                                                {
                                                    failure = failure.with_span(span.clone());
                                                }
                                            }
                                        }
                                        failure
                                    })?;
                            units.extend(unit);
                            Ok(bindings)
                        },
                        budget.as_ref(),
                        &cancellation,
                        work,
                    )?;
                    if libraries::runs(spec)? {
                        for library in units {
                            let function = self.initializers.get(&library).copied();
                            self.emit(initializer, Op::InvokeLibrary { library, function })?;
                        }
                    }
                    for (name, binding) in next {
                        self.expansion.cancellation.check()?;
                        if let Some(budget) = &self.expansion.budget {
                            budget.work(1)?;
                        }
                        libraries::insert(&mut imports, name, binding)?;
                    }
                    if imports.len() > self.limits.syntax_nodes {
                        return Err(Error::try_message(
                            ErrorKind::Resource,
                            "Import binding limit exceeded",
                        ));
                    }
                }
            }
        }
        Ok(if explicit { Some(imports) } else { None })
    }
    fn resolve_library(
        &mut self,
        reference: &RuntimeDatum,
        work: &libraries::ResolutionWork,
    ) -> Result<(Imports, Option<usize>)> {
        let (library_name, version) = parts(reference)?;
        let policy = self.expansion.security.as_deref();
        if policy.is_some_and(|p| p.mode == crate::SecurityMode::DataOnly) {
            return Err(crate::security::security_error(
                "security:profile-denied: library imports forbidden in L0 DATA_ONLY mode",
            ));
        }
        if library_name.first().copied() == Some("rnrs") {
            if library_name.len() == 1 && policy.is_some_and(|p| !p.allow_rnrs_umbrella) {
                return Err(crate::security::security_error(
                    "security:library-denied: composite (rnrs) umbrella library is forbidden by security policy",
                ));
            }
            let effective_set = match policy {
                Some(p) if !p.is_trusted() => &p.allowed_libraries,
                _ => &self.realm.library_set,
            };
            let is_restricted = policy.is_some_and(|p| !p.is_trusted());
            let mut resolved =
                libraries::standard_imports(&library_name, version, effective_set).map_err(|e| {
                    if is_restricted && e.kind == ErrorKind::Library {
                        crate::security::security_error(
                            "security:library-denied: standard library is forbidden by security policy",
                        )
                    } else {
                        e
                    }
                })?;
            if let Some(policy) = policy
                && !policy.denied_bindings.is_empty()
            {
                let mut filtered = Imports::new();
                for (name, binding) in resolved {
                    if !policy.is_binding_denied(&name)
                        && !policy.is_binding_denied(&binding.canonical)
                    {
                        libraries::insert(&mut filtered, name, binding)?;
                    }
                }
                resolved = filtered;
            }
            return Ok((resolved, None));
        }
        if policy.is_some_and(|p| {
            matches!(
                p.mode,
                crate::SecurityMode::RestrictedExpr | crate::SecurityMode::RestrictedPure
            )
        }) {
            return Err(crate::security::security_error(
                "security:library-denied: non-standard libraries are forbidden in L1 mode",
            ));
        }
        let index = self
            .realm
            .select_library(&library_name, version)?
            .ok_or_else(|| libraries::lookup_error("No matching library", &library_name))?;
        if let Some(exports) = &self.realm.libraries[index].loaded {
            return Ok((self.expansion.copy_imports(exports)?, Some(index)));
        }
        if self.loading.len() >= 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Library dependency depth limit exceeded",
            ));
        }
        if !self.loading.insert(index) {
            return Err(library_error("Cyclic library imports"));
        }
        if self.loading.len() > self.limits.syntax_depth {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Library dependency depth exceeded",
            ));
        }
        let library = self.realm.libraries[index].clone();
        let declaration = &library.declaration;
        let function = self.push_function_slot()?;
        let imported = self
            .resolve_import_forms(&declaration.body, &declaration.body_syntax, function, work)?
            .unwrap_or_default();
        let saved_imports = self
            .imports
            .replace(crate::libraries::share_imports(imported)?);
        let saved_globals = core::mem::take(&mut self.globals);
        let saved_slots = core::mem::take(&mut self.global_slots);
        let saved_namespace = self.namespace.replace(alloc::format!("\0library:{index}:"));
        let saved_macros = core::mem::replace(&mut self.macro_scopes, vec![SyntaxScope::default()]);
        let saved_records =
            core::mem::replace(&mut self.record_scopes, vec![RecordScope::default()]);
        if let Some(imports) = &self.imports {
            for (local, binding) in imports.iter() {
                self.realm.import_record(
                    local,
                    binding,
                    &mut self.record_scopes[0],
                    self.expansion,
                )?;
            }
        }
        // 第一个表单是 import。原生库在上面的 loaded 分支返回。
        let body = declaration
            .body_syntax
            .get(1..)
            .ok_or_else(|| library_error("Missing library import"))?;
        // JVM 为每个库单独编译。库与主程序各自限制展开，共用执行域的累计资源账本。
        let parent_expansions = core::mem::take(&mut self.macro_expansions);
        let parent_work = core::mem::take(&mut self.expansion_work);
        let compiled = self.body(function, body, false);
        self.macro_expansions = parent_expansions;
        self.expansion_work = parent_work;
        compiled?;
        self.emit(function, Op::Return)?;
        let mut exported = Imports::new();
        for export in &declaration.exports {
            let local = &export.local;
            let record = self.record_scopes[0].get(local);
            let binding = if let Some(id) = self.macro_scopes[0].bindings.get(local) {
                Binding {
                    canonical: alloc::format!("\0macro:{id}"),
                    syntax: true,
                    phases: libraries::Phases::Run,
                }
            } else if self.globals.contains_key(local) || record.is_some() {
                Binding {
                    canonical: self.slot(local),
                    syntax: record.is_some(),
                    phases: libraries::Phases::Run,
                }
            } else if let Some(binding) =
                self.imports.as_ref().and_then(|imports| imports.get(local))
            {
                binding.try_copy()?
            } else {
                return Err(library_error("Export refers to missing binding"));
            };
            if let Some(record) = record {
                self.realm
                    .export_record(&binding.canonical, record, self.expansion)?;
            }
            self.freeze_binding(&binding)?;
            libraries::insert(
                &mut exported,
                crate::syntax::identifier_text(export.external())?,
                binding,
            )?;
        }
        self.imports = saved_imports;
        self.globals = saved_globals;
        self.global_slots = saved_slots;
        self.namespace = saved_namespace;
        self.macro_scopes = saved_macros;
        self.record_scopes = saved_records;
        let cached = crate::libraries::share_imports(self.expansion.copy_imports(&exported)?)?;
        self.realm.mutable_libraries(self.expansion)?[index].loaded = Some(cached);
        self.loading.remove(&index);
        self.initializers.insert(index, function);
        Ok((exported, Some(index)))
    }
    fn freeze_binding(&mut self, binding: &Binding) -> Result<()> {
        if !binding.syntax {
            self.realm.freeze_name(&binding.canonical, self.expansion)?;
            return Ok(());
        }
        if let Some(id) = binding
            .canonical
            .strip_prefix("\0macro:")
            .and_then(|n| n.parse().ok())
        {
            self.macros
                .freeze_runtime_bindings(id, &mut self.realm, self.expansion)?;
        }
        Ok(())
    }
    pub(super) async fn validate_frozen(&self, steps: core::num::NonZeroUsize) -> Result<()> {
        self.expansion.cancellation.check()?;
        if self.realm.frozen.is_none() {
            return Ok(());
        }
        let mut slice = CompileSlice::new(steps);
        for function in &self.functions {
            slice.step(&self.expansion.cancellation).await?;
            for op in function.code.iter() {
                slice.step(&self.expansion.cancellation).await?;
                if let Op::Set(slot) = op {
                    if self.realm.is_frozen(slot) {
                        return Err(error("Cannot assign exported library binding"));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod realm_library_snapshot {
    use super::*;
    use crate::resources::ResourceBudget;

    fn populated() -> Realm {
        let src = alloc::format!(
            "(library (keep) (export x) (import (rnrs)) (define x \"{}\"))",
            "a".repeat(65_536)
        );
        let nodes = crate::DatumReader::new("snapshot.ss", &src, Limits::default())
            .unwrap()
            .read_all()
            .unwrap();
        let mut realm = Realm::default();
        let expansion = Expansion::default();
        crate::arithmetic_slice::finish(realm.add_libraries(
            &nodes,
            &expansion,
            core::num::NonZeroUsize::MAX,
        ))
        .unwrap();
        realm
    }

    #[test]
    fn collection_library_keeps_all_forms_when_locations_are_partial() {
        let source = "(library (example) (export a b) (import (rnrs)) (define a '#(x y)) (define b '(a . b)))";
        let nodes = crate::DatumReader::new("partial.ss", source, Limits::default())
            .unwrap()
            .read_all()
            .unwrap();
        assert_eq!(nodes[0].children.len(), 6);
        for keep in 0..=6 {
            let mut input = nodes.clone();
            input[0].children.truncate(keep);
            let mut realm = Realm::default();
            crate::arithmetic_slice::finish(realm.add_libraries(
                &input,
                &Expansion::default(),
                core::num::NonZeroUsize::MIN,
            ))
            .unwrap();
            let decl = &realm.libraries[0].declaration;
            assert_eq!(decl.body_syntax.len(), 3);
            for (i, form) in decl.body_syntax.iter().enumerate() {
                assert_eq!(form.source().is_some(), keep > i + 3);
                assert_eq!(form.runtime().unwrap(), decl.body[i]);
            }
        }
    }

    #[test]
    fn source_library_registration_can_cancel_inside_renames_and_retry() {
        use core::{
            future::Future,
            num::NonZeroUsize,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let names = (0..128)
            .map(|i| alloc::format!("(a b{i})"))
            .collect::<Vec<_>>()
            .join(" ");
        let source = alloc::format!(
            "(library (test (1)) (export (rename {names})) (import (rnrs)) (define a 42))"
        );
        let nodes = crate::DatumReader::new("rename.ss", &source, Limits::default())
            .unwrap()
            .read_all()
            .unwrap();
        let mut realm = Realm::default();
        let expansion = Expansion::default();
        let width = NonZeroUsize::new(8).unwrap();
        {
            let mut pending = pin!(realm.add_libraries(&nodes, &expansion, width));
            let mut cx = Context::from_waker(Waker::noop());
            for _ in 0..8 {
                assert!(pending.as_mut().poll(&mut cx).is_pending());
            }
            expansion.cancellation.cancel();
            assert!(
                matches!(pending.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
            );
        }
        assert!(realm.libraries.is_empty());
        assert_eq!(realm.declaration_count, 0);
        expansion.cancellation.reset_owned();
        let program =
            crate::arithmetic_slice::finish(realm.add_libraries(&nodes, &expansion, width))
                .unwrap();
        assert!(program.is_empty());
        assert_eq!(realm.declaration_count, 1);
        let data = &realm.libraries[0].declaration;
        assert_eq!(data.version, [BigInt::from(1)]);
        assert_eq!(data.exports.len(), 128);
        assert_eq!(data.exports.last().unwrap().external(), "b127");
        assert_eq!(
            data.body_syntax[1].source(),
            Some(&nodes[0].children[4].span)
        );
    }

    fn compile_cached_import(exports: Imports, bytes: u64, work: u64) -> Result<Program> {
        let mut realm = populated();
        realm.mutable_libraries(&Expansion::default())?[0].loaded =
            Some(triomphe::Arc::new(exports));
        let mut expansion = Expansion::default();
        expansion.attach_budget(Some(ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: bytes,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: work,
        })?));
        let only_x = RuntimeDatum::list(vec![
            RuntimeDatum::symbol("only"),
            RuntimeDatum::list(vec![RuntimeDatum::symbol("keep")]),
            RuntimeDatum::symbol("x"),
        ]);
        compile_environment(
            vec![only_x],
            &Limits::default(),
            realm,
            &mut expansion,
            None,
        )
    }

    #[test]
    fn native_export_setup_obeys_slice_budget_and_keeps_slot_order() {
        use core::{
            future::Future,
            num::NonZeroUsize,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let function =
            crate::NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(42)?])).unwrap();
        let libraries = ["first", "second"].map(|name| {
            crate::NativeLibrary::new(
                name,
                vec![6],
                (0..128)
                    .map(|i| (alloc::format!("f{i:03}"), function.clone()))
                    .collect(),
            )
            .unwrap()
        });
        let expansion = Expansion::default();
        let width = NonZeroUsize::new(16).unwrap();
        let mut cx = Context::from_waker(Waker::noop());
        let mut cancelled = Realm::default();
        {
            let mut run = pin!(cancelled.add_native_libraries(&libraries, &expansion, width));
            for _ in 0..9 {
                assert!(run.as_mut().poll(&mut cx).is_pending());
            }
            expansion.cancellation.cancel();
            assert!(
                matches!(run.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
            );
        }
        assert_eq!(cancelled.libraries.len(), 1);
        expansion.cancellation.reset_owned();
        for steps in [width, NonZeroUsize::MAX] {
            let mut realm = Realm::default();
            let mut polls = 0;
            {
                let mut run = pin!(realm.add_native_libraries(&libraries, &expansion, steps));
                loop {
                    polls += 1;
                    if let Poll::Ready(result) = run.as_mut().poll(&mut cx) {
                        result.unwrap();
                        break;
                    }
                }
            }
            assert_eq!(polls, if steps == width { 17 } else { 1 });
            for (i, library) in realm.libraries.iter().enumerate() {
                let exports = library.loaded.as_ref().unwrap();
                for (n, (_, binding)) in exports.iter().enumerate() {
                    assert_eq!(
                        binding.canonical,
                        alloc::format!("\0native:{}", i * 128 + n)
                    );
                    assert!(realm.is_frozen(&binding.canonical));
                }
                assert_eq!(exports.len(), 128);
            }
        }
    }

    #[test]
    fn filtered_cached_import_accounts_for_every_copied_export_name_and_canonical_name() {
        let binding = Binding {
            canonical: "x".into(),
            syntax: false,
            phases: libraries::Phases::Run,
        };
        for (key, canonical) in [
            ("n".repeat(65_536), "y".into()),
            ("y".into(), "c".repeat(65_536)),
        ] {
            let exports = Imports::from([
                ("x".into(), binding.clone()),
                (
                    key,
                    Binding {
                        canonical,
                        ..binding.clone()
                    },
                ),
            ]);
            assert!(compile_cached_import(exports.clone(), 1_000_000, 1_000_000).is_ok());
            assert!(
                matches!(compile_cached_import(exports, 32_768, 1_000_000), Err(e) if e.kind == ErrorKind::Resource)
            );
        }
    }

    #[test]
    fn filtered_cached_import_accounts_for_unselected_phase_magnitudes() {
        let small = Binding {
            canonical: "x".into(),
            syntax: false,
            phases: libraries::Phases::Run,
        };
        let large = Binding {
            canonical: "y".into(),
            phases: libraries::Phases::from_levels(vec![BigInt::from(1) << 524_288usize]).unwrap(),
            ..small.clone()
        };
        let exports = Imports::from([("x".into(), small), ("y".into(), large)]);
        assert!(compile_cached_import(exports.clone(), 1_000_000, 1_000_000).is_ok());
        assert!(
            matches!(compile_cached_import(exports, 1_000_000, 32_768), Err(e) if e.kind == ErrorKind::Resource)
        );
    }

    #[test]
    fn reading_and_detaching_preserve_the_library_body_and_locations() {
        let original = populated();
        let mut next = original.clone();
        assert!(triomphe::Arc::ptr_eq(&next.libraries, &original.libraries));
        next.mutable_libraries(&Expansion::default()).unwrap()[0].loaded =
            Some(triomphe::Arc::new(Imports::new()));
        assert!(!triomphe::Arc::ptr_eq(&next.libraries, &original.libraries));
        let (old, new) = (&original.libraries[0], &next.libraries[0]);
        assert!(triomphe::Arc::ptr_eq(&old.declaration, &new.declaration));
        assert!(!old.declaration.body_syntax.is_empty());
        assert_eq!(
            old.declaration.body_syntax.as_ptr(),
            new.declaration.body_syntax.as_ptr()
        );
        assert!(old.loaded.is_none());
        assert!(new.loaded.is_some());
    }

    #[test]
    fn copying_library_table_checks_bytes_and_work_before_changing_state() {
        let original = populated();
        for (bytes, work) in [(1, 1024), (1024, 1)] {
            let mut next = original.clone();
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
            assert!(
                matches!(next.mutable_libraries(&expansion), Err(e) if e.kind == ErrorKind::Resource)
            );
            assert!(triomphe::Arc::ptr_eq(&next.libraries, &original.libraries));
            assert!(next.mutable_libraries(&Expansion::default()).is_ok());
        }
    }

    #[test]
    fn read_only_and_failed_interactions_keep_the_previous_library_state() {
        let limits = Limits::default();
        let sources = crate::DatumReader::new(
            "dep.ss",
            "(library (dependency) (export x) (import (rnrs)) (define x 42))",
            limits.clone(),
        )
        .unwrap()
        .read_all()
        .unwrap();
        let compile = |realm: Realm, source: &str| {
            let mut expansion = Expansion::default();
            expansion.locations =
                crate::DatumReader::new("next.ss", source, limits.clone())?.read_all()?;
            compile_interaction(&limits, realm, &sources, &[], &mut expansion)
        };
        let initial = compile(Realm::default(), "0").unwrap().realm;
        let read = compile(initial.clone(), "(+ 1 2)").unwrap().realm;
        assert!(triomphe::Arc::ptr_eq(&initial.libraries, &read.libraries));
        assert!(compile(initial.clone(), "(import (dependency)) (if)").is_err());
        assert!(initial.libraries[0].loaded.is_none());
        let imported = compile(initial.clone(), "(import (dependency)) x")
            .unwrap()
            .realm;
        assert!(imported.libraries[0].loaded.is_some());
        assert!(initial.libraries[0].loaded.is_none());
        assert!(triomphe::Arc::ptr_eq(
            &initial.libraries[0].declaration,
            &imported.libraries[0].declaration
        ));
    }
}
