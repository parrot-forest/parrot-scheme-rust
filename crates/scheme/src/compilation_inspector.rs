use crate::compiler::{self, Datum};
use crate::resources::ResourceBudget;
use crate::{Cancellation, Error, HostIo, HostIoResult, HostStream, Limits, Result, SourceSpan};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::fmt;
use sha2::{Digest, Sha256};
use spin::Mutex;

#[path = "inspection_identities.rs"]
mod inspection_identities;

const TEXT_LIMIT: usize = 1_048_576;

#[derive(Clone, Debug)]
pub struct InspectionIdentifier {
    pub name: String,
    pub reference_identity: usize,
    pub binding_identity: usize,
}
#[derive(Clone, Debug)]
pub struct ExpansionStep {
    pub keyword: String,
    pub input: String,
    pub output: String,
    pub invocation: Option<SourceSpan>,
    pub definition: Option<SourceSpan>,
    identifiers: Vec<InspectionIdentifier>,
}
impl ExpansionStep {
    pub fn identifiers(&self) -> &[InspectionIdentifier] {
        &self.identifiers
    }
}

#[derive(Clone, Debug)]
pub struct Inspection {
    pub source_sha256: String,
    pub transformer_output: String,
    pub truncated: bool,
    steps: Vec<ExpansionStep>,
    bytecode: Vec<String>,
}
impl Inspection {
    pub fn steps(&self) -> &[ExpansionStep] {
        &self.steps
    }
    pub fn bytecode(&self) -> &[String] {
        &self.bytecode
    }
}

/// 显式编译入口；执行编译期 transformer，不执行程序体或库运行期初始化。
pub struct CompilationInspector;
impl CompilationInspector {
    pub fn inspect(
        name: &str,
        source: &str,
        libraries: &BTreeMap<String, String>,
        limits: Limits,
        cancellation: Cancellation,
    ) -> Result<Inspection> {
        Self::compile_for_host(
            name,
            source,
            libraries,
            limits,
            cancellation,
            false,
            crate::HOST_LINE_SEPARATOR,
        )
    }
    pub fn disassemble(
        name: &str,
        source: &str,
        libraries: &BTreeMap<String, String>,
        limits: Limits,
        cancellation: Cancellation,
    ) -> Result<Inspection> {
        Self::compile_for_host(
            name,
            source,
            libraries,
            limits,
            cancellation,
            true,
            crate::HOST_LINE_SEPARATOR,
        )
    }
    /// 在指定的宿主换行环境中展开宏，可选输出字节码。
    pub fn compile_for_host(
        name: &str,
        source: &str,
        libraries: &BTreeMap<String, String>,
        mut limits: Limits,
        cancellation: Cancellation,
        bytecode: bool,
        line_separator: &str,
    ) -> Result<Inspection> {
        crate::native::check_entry()?;
        cancellation.check()?;
        let budget = ResourceBudget::new(limits.resources)?;
        let collector = triomphe::Arc::try_new(Collector {
            state: Mutex::new(State::default()),
            budget: budget.clone(),
            cancellation: cancellation.clone(),
        })
        .map_err(|_| Error::allocation_failed("Inspection collector allocation failed"))?;
        // 输出由收集器逐标量限长，VM不再把诊断截断误判为程序资源失败。
        limits.output_bytes = usize::MAX;
        let mut expansion = compiler::Expansion::with_token(cancellation.clone());
        expansion.native_eol = crate::codecs::Eol::from_separator(line_separator);
        expansion.budget = Some(budget.clone());
        expansion.host_io = Some(crate::host_io::HostStreams::Inspection(collector.clone()));
        expansion.inspector = Some(collector.clone());
        let result = (|| {
            let mut library_forms = Vec::new();
            for (library_name, text) in libraries {
                budget.source(library_name, text, &cancellation)?;
                let mut reader = crate::DatumReader::from_text(
                    crate::source_name::copy_name_text(library_name)?,
                    text,
                    limits.clone(),
                    cancellation.clone(),
                )?;
                reader.budget = Some(budget.clone());
                let nodes = reader.read_all()?;
                library_forms
                    .try_reserve(nodes.len())
                    .map_err(|_| Error::allocation_failed("Library location allocation failed"))?;
                library_forms.extend(nodes);
            }
            budget.source(name, source, &cancellation)?;
            let mut reader = crate::DatumReader::from_text(
                crate::source_name::copy_name_text(name)?,
                source,
                limits.clone(),
                cancellation.clone(),
            )?;
            reader.budget = Some(budget.clone());
            expansion.locations = reader.read_all()?;
            let program =
                compiler::compile_libraries(&limits, &library_forms, &mut expansion, &[])?;
            if bytecode {
                collector.disassemble(&program)?;
            }
            let mut state = collector.state.lock();
            budget
                .allocate(64 + (state.steps.len() as u64) * 8 + (state.printed.len() as u64) * 2)?;
            Ok(Inspection {
                source_sha256: Collector::copy_text(&reader.source().identity().sha256)?,
                transformer_output: core::mem::take(&mut state.printed),
                truncated: state.truncated,
                steps: core::mem::take(&mut state.steps),
                bytecode: core::mem::take(&mut state.bytecode),
            })
        })();
        let cleanup = expansion.close_files();
        if result.is_err() {
            if let Some(error) = collector.state.lock().failure.take() {
                return crate::error::merge_cleanup(Err(error), cleanup);
            }
        }
        crate::error::merge_cleanup(result, cleanup)
    }
}
#[derive(Default)]
struct State {
    failure: Option<Error>,
    printed: String,
    printed_units: usize,
    pending: Vec<u8>,
    text: usize,
    truncated: bool,
    identities: inspection_identities::Identities,
    steps: Vec<ExpansionStep>,
    bytecode: Vec<String>,
}

// The collector retains the full diagnostic. Boxing this marker allocates no memory.
#[derive(Debug)]
pub(crate) struct OutputAllocationFailure;

impl fmt::Display for OutputAllocationFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Inspection output allocation failed")
    }
}
impl core::error::Error for OutputAllocationFailure {}

#[derive(Debug)]
pub(crate) struct OutputCancelled;

// These boxed error markers must remain allocation-free under persistent OOM.
const _: () = assert!(core::mem::size_of::<OutputAllocationFailure>() == 0);
const _: () = assert!(core::mem::size_of::<OutputCancelled>() == 0);

impl fmt::Display for OutputCancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Evaluation cancelled")
    }
}
impl core::error::Error for OutputCancelled {}

impl State {
    fn write_failure(&mut self, primary: Error) -> HostIoResult<()> {
        use alloc::boxed::Box;
        use fallible_collections::FallibleBox;

        let cancelled = primary.kind == crate::ErrorKind::Cancelled;
        let diagnostic = primary.diagnostic_copy();
        self.failure = Some(primary);
        match <Box<Error> as FallibleBox<_>>::try_new(diagnostic) {
            Ok(cause) => Err(cause),
            Err(_) if cancelled => Err(Box::new(OutputCancelled)),
            Err(_) => Err(Box::new(OutputAllocationFailure)),
        }
    }

    fn allocation_failure(&mut self, message: &str) -> HostIoResult<()> {
        self.failure = Some(Error::allocation_failed(message));
        Err(alloc::boxed::Box::new(OutputAllocationFailure))
    }
}

#[derive(Default)]
struct Rendered {
    text: String,
    units: usize,
}
pub(crate) struct Collector {
    state: Mutex<State>,
    budget: ResourceBudget,
    cancellation: Cancellation,
}
struct BudgetText<'a> {
    collector: &'a Collector,
    text: String,
    failure: Option<Error>,
}
impl fmt::Write for BudgetText<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.failure.is_some() {
            return Err(fmt::Error);
        }
        let result = (|| {
            self.collector.cancellation.check()?;
            self.collector
                .budget
                .reserve(text.len() as u64, 0, 0, text.len() as u64)?;
            self.text
                .try_reserve(text.len())
                .map_err(|_| Error::allocation_failed("Inspection workspace allocation failed"))?;
            self.text.push_str(text);
            Ok(())
        })();
        if let Err(error) = result {
            self.failure = Some(error);
            return Err(fmt::Error);
        }
        Ok(())
    }
}
impl Collector {
    fn format(&self, arguments: fmt::Arguments<'_>) -> Result<String> {
        self.cancellation.check()?;
        let mut output = BudgetText {
            collector: self,
            text: String::new(),
            failure: None,
        };
        let formatted = fmt::write(&mut output, arguments);
        if let Some(error) = output.failure {
            return Err(error);
        }
        if formatted.is_err() {
            return Err(Error::allocation_failed("Inspection formatting failed"));
        }
        Ok(output.text)
    }
    pub(crate) fn expanded(
        &self,
        c: &compiler::Compiler<'_>,
        keyword: &str,
        input: &Datum,
        output: &Datum,
        invocation: Option<SourceSpan>,
        definition: Option<SourceSpan>,
    ) -> Result<()> {
        let mut state = self.state.lock();
        if state.truncated {
            return Ok(());
        }
        let mut identifiers = Vec::new();
        let mut before = Rendered::default();
        let mut after = Rendered::default();
        if !self.render(c, &mut state, input, &mut before, &mut Vec::new(), 0)?
            || !self.render(c, &mut state, output, &mut after, &mut identifiers, 0)?
            || state.text + before.units + after.units > TEXT_LIMIT
        {
            state.truncated = true;
            return Ok(());
        }
        self.budget
            .allocate(96u64.saturating_add(keyword.len() as u64))?;
        state
            .steps
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Inspection step allocation failed"))?;
        let keyword = Self::copy_text(keyword)?;
        state.text += before.units + after.units;
        state.steps.push(ExpansionStep {
            keyword,
            input: before.text,
            output: after.text,
            invocation,
            definition,
            identifiers,
        });
        Ok(())
    }
    fn append(&self, out: &mut Rendered, value: &str) -> Result<bool> {
        self.cancellation.check()?;
        self.budget.work(value.len() as u64)?;
        let units = value.encode_utf16().count();
        if units > TEXT_LIMIT - out.units {
            return Ok(false);
        }
        self.budget.allocate(4 * value.len() as u64)?;
        out.text
            .try_reserve(value.len())
            .map_err(|_| Error::allocation_failed("Inspection text allocation failed"))?;
        out.text.push_str(value);
        out.units += units;
        Ok(true)
    }
    fn append_symbol(&self, out: &mut Rendered, name: &str) -> Result<bool> {
        self.cancellation.check()?;
        self.budget.check_work(name.len() as u64)?;
        let mut buffer = [0; 9];
        let mut bytes = 0usize;
        let mut units = 0usize;
        for (offset, c) in name.char_indices() {
            self.cancellation.check()?;
            let spelling = crate::reader::symbol_character(name, offset, c, &mut buffer);
            bytes = bytes.saturating_add(spelling.len());
            units = units.saturating_add(spelling.encode_utf16().count());
        }
        self.budget.work(bytes as u64)?;
        if units > TEXT_LIMIT - out.units {
            return Ok(false);
        }
        self.budget.allocate(4 * bytes as u64)?;
        out.text
            .try_reserve(bytes)
            .map_err(|_| Error::allocation_failed("Inspection text allocation failed"))?;
        if bytes == name.len() {
            out.text.push_str(name);
        } else {
            for (offset, c) in name.char_indices() {
                self.cancellation.check()?;
                out.text.push_str(crate::reader::symbol_character(
                    name,
                    offset,
                    c,
                    &mut buffer,
                ));
            }
        }
        out.units += units;
        Ok(true)
    }
    fn identity(&self, state: &mut State, key: String) -> Result<usize> {
        self.cancellation.check()?;
        self.budget.work(key.len() as u64)?;
        let mut digest = Sha256::new();
        for chunk in key.as_bytes().chunks(4096) {
            self.cancellation.check()?;
            digest.update(chunk);
        }
        let hash = u64::from_le_bytes(digest.finalize()[..8].try_into().unwrap());
        if let Some(id) = state.identities.find(hash, &key) {
            return Ok(id);
        }
        let bytes = 64 + key.len() as u64;
        self.budget.check_allocation(bytes)?;
        state
            .identities
            .reserve_one()
            .map_err(|_| Error::allocation_failed("Inspection identity table allocation failed"))?;
        self.budget.allocate(bytes)?;
        Ok(state.identities.insert_reserved(hash, key))
    }
    fn literal(&self, out: &mut Rendered, value: &crate::Datum, _depth: usize) -> Result<bool> {
        self.cancellation.check()?;
        let mut stopped = false;
        value.render_to(
            false,
            &mut |character| {
                if stopped {
                    return Ok(());
                }
                self.budget.work(1)?;
                let mut encoded = [0u8; 4];
                let text = character.encode_utf8(&mut encoded);
                let units = character.len_utf16();
                if units > TEXT_LIMIT.saturating_sub(out.units) {
                    stopped = true;
                    return Ok(());
                }
                self.budget.allocate(text.len() as u64)?;
                out.text.try_reserve(text.len()).map_err(|_| {
                    Error::allocation_failed("Inspection literal allocation failed")
                })?;
                out.text.push_str(text);
                out.units += units;
                Ok(())
            },
            &mut || self.cancellation.check(),
        )?;
        Ok(!stopped)
    }
    fn render(
        &self,
        c: &compiler::Compiler<'_>,
        state: &mut State,
        datum: &Datum,
        out: &mut Rendered,
        identifiers: &mut Vec<InspectionIdentifier>,
        depth: usize,
    ) -> Result<bool> {
        self.cancellation.check()?;
        self.budget.work(1)?;
        if depth > 256 {
            return Ok(false);
        }
        self.budget.allocate(48)?;
        match datum {
            Datum::Symbol(name, _) => {
                let identity = self.identity(state, self.format(format_args!("symbol:{name}"))?)?;
                self.record_identifier(identifiers, name, identity, identity)?;
                self.append_symbol(out, name)
            }
            Datum::Identifier(id) => {
                let reference =
                    self.identity(state, self.format(format_args!("reference:{}", id.key))?)?;
                let introduced = c.introductions.get(&id.key).is_some();
                let binding = if introduced {
                    self.format(format_args!("reference:{}", id.key))?
                } else {
                    self.format(format_args!(
                        "binding:{:?}",
                        c.realm.resolve_identifier_ref(id)
                    ))?
                };
                let binding = self.identity(state, binding)?;
                self.record_identifier(identifiers, &id.name, reference, binding)?;
                self.append_symbol(out, &id.name)
            }
            Datum::List(items, tail, _) => {
                if !self.append(out, "(")? {
                    return Ok(false);
                }
                for (i, item) in items.iter().enumerate() {
                    if i > 0 && !self.append(out, " ")? {
                        return Ok(false);
                    }
                    if !self.render(c, state, item, out, identifiers, depth + 1)? {
                        return Ok(false);
                    }
                }
                if let Some(tail) = tail {
                    if !self.append(out, " . ")?
                        || !self.render(c, state, tail, out, identifiers, depth + 1)?
                    {
                        return Ok(false);
                    }
                }
                self.append(out, ")")
            }
            Datum::Vector(items, _) => {
                if !self.append(out, "#(")? {
                    return Ok(false);
                }
                for (i, item) in items.iter().enumerate() {
                    if i > 0 && !self.append(out, " ")? {
                        return Ok(false);
                    }
                    if !self.render(c, state, item, out, identifiers, depth + 1)? {
                        return Ok(false);
                    }
                }
                self.append(out, ")")
            }
            Datum::Core(name) | Datum::Builtin(name) => self.append(out, name),
            Datum::Literal(value, _) | Datum::Constant(value) => self.literal(out, value, depth),
            Datum::Boolean(value, _) => self.append(out, if *value { "#t" } else { "#f" }),
            Datum::Unspecified => self.append(out, "#<unspecified>"),
            _ => self.append(out, "#<compiler>"),
        }
    }
    fn line(&self, state: &mut State, line: String) -> Result<()> {
        self.cancellation.check()?;
        self.budget.work(line.len() as u64)?;
        let units = line.encode_utf16().count();
        if state.text + units > TEXT_LIMIT {
            state.truncated = true;
            return Ok(());
        }
        self.budget.allocate(32 + 2 * units as u64)?;
        state
            .bytecode
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Inspection bytecode allocation failed"))?;
        state.text += units;
        state.bytecode.push(line);
        Ok(())
    }
    fn disassemble(&self, program: &compiler::Program) -> Result<()> {
        let mut state = self.state.lock();
        for (i, function) in program.functions.iter().enumerate() {
            if state.truncated {
                break;
            }
            self.line(
                &mut state,
                self.format(format_args!(
                    "code #{i} {} arity={}{} locals={}",
                    function.name,
                    function.params.len(),
                    if function.rest.is_some() { "+" } else { "" },
                    function.locals.len()
                ))?,
            )?;
            for (pc, op) in function.code.iter().enumerate() {
                self.cancellation.check()?;
                self.budget.work(1)?;
                if state.truncated {
                    break;
                }
                let source = function
                    .locations
                    .get(pc)
                    .and_then(Option::as_ref)
                    .map(|span| match span.source.as_ref() {
                        Some(id) => self.format(format_args!("{span}@sha256:{}", id.sha256)),
                        None => self.format(format_args!("{span}")),
                    })
                    .transpose()?
                    .unwrap_or_default();
                let source = if source.is_empty() {
                    "<synthetic>"
                } else {
                    &source
                };
                let depth = function
                    .lexical_depths
                    .get(pc)
                    .and_then(|depth| *depth)
                    .map(|depth| self.format(format_args!(" depth={depth}")))
                    .transpose()?
                    .unwrap_or_default();
                let mut operation = Self::copy_text(op.descriptor().opcode)?;
                operation.make_ascii_uppercase();
                let operand = match op {
                    compiler::Op::Closure(id) => self.format(format_args!("code #{id}"))?,
                    // Lexical slot addressing only optimises named binding access;
                    // listings keep showing the binding name.
                    compiler::Op::LoadLocal(..) | compiler::Op::SetLocal(..) => {
                        let name = op.lexical_binding_name(&program.functions, i).unwrap_or("");
                        self.format(format_args!("{name:?}"))?
                    }
                    _ => self.format(format_args!("{op:?}"))?,
                };
                self.line(
                    &mut state,
                    self.format(format_args!("{pc} {operation} {operand}{depth} @ {source}"))?,
                )?;
            }
        }
        Ok(())
    }
    fn copy_text(text: &str) -> Result<String> {
        let mut copy = String::new();
        copy.try_reserve_exact(text.len())
            .map_err(|_| Error::allocation_failed("Inspection text copy allocation failed"))?;
        copy.push_str(text);
        Ok(copy)
    }
    fn record_identifier(
        &self,
        identifiers: &mut Vec<InspectionIdentifier>,
        name: &str,
        reference_identity: usize,
        binding_identity: usize,
    ) -> Result<()> {
        self.cancellation.check()?;
        self.budget.reserve(
            (core::mem::size_of::<InspectionIdentifier>() as u64).saturating_add(name.len() as u64),
            0,
            0,
            name.len() as u64,
        )?;
        identifiers
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Inspection identifier allocation failed"))?;
        identifiers.push(InspectionIdentifier {
            name: Self::copy_text(name)?,
            reference_identity,
            binding_identity,
        });
        Ok(())
    }
}
impl HostIo for Collector {
    fn read(&self, _: &mut [u8]) -> HostIoResult<usize> {
        Ok(0)
    }
    fn write(&self, _: HostStream, bytes: &[u8]) -> HostIoResult<()> {
        let mut state = self.state.lock();
        if let Err(error) = self
            .cancellation
            .check()
            .and_then(|()| self.budget.work(bytes.len() as u64))
        {
            return state.write_failure(error);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        if state.pending.capacity() < 4 {
            if let Err(error) = self.budget.allocate(8) {
                return state.write_failure(error);
            }
            if state.pending.try_reserve(4).is_err() {
                return state.allocation_failure("Inspection decoder allocation failed");
            }
        }
        for byte in bytes {
            if let Err(error) = self.cancellation.check() {
                return state.write_failure(error);
            }
            state.pending.push(*byte);
            while let Some((scalar, count)) = crate::utf8_capture::next(&state.pending, false) {
                state.pending.drain(..count);
                let units = scalar.len_utf16();
                if units > TEXT_LIMIT - state.printed_units {
                    state.truncated = true;
                    continue;
                }
                if let Err(error) = self.budget.allocate(4 * units as u64) {
                    return state.write_failure(error);
                }
                if state.printed.try_reserve(scalar.len_utf8()).is_err() {
                    return state.allocation_failure("Inspection output allocation failed");
                }
                state.printed_units += units;
                state.printed.push(scalar);
            }
        }
        Ok(())
    }
    fn flush(&self, _: HostStream) -> HostIoResult<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "inspector_text_budget_tests.rs"]
mod text_budget_tests;

#[cfg(test)]
#[path = "inspector_workspace_budget_tests.rs"]
mod workspace_budget_tests;

#[cfg(test)]
#[path = "inspector_formatting_budget_tests.rs"]
mod formatting_budget_tests;
