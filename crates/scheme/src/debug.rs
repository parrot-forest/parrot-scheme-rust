use super::*;
use alloc::collections::VecDeque;
#[path = "debug_render.rs"]
mod rendering;

fn snapshot_text(value: &str) -> Option<String> {
    let mut owned = String::new();
    owned.try_reserve_exact(value.len()).ok()?;
    owned.push_str(value);
    Some(owned)
}

fn snapshot_format(args: core::fmt::Arguments<'_>) -> Option<String> {
    let mut text = rendering::Text::new();
    text.append(args).ok()?;
    Some(text.value)
}

fn snapshot_field(text: Option<String>, truncated: &mut bool) -> String {
    text.unwrap_or_else(|| {
        *truncated = true;
        String::new()
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugMode {
    #[default]
    Continue,
    Instruction,
    Step,
    Next,
    Finish,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugTrace {
    #[default]
    Off,
    Calls,
    Instructions,
}
#[derive(Clone, Debug)]
pub struct DebugEvent {
    pub instructions: u64,
    pub source: crate::SourceSpan,
    pub depth: usize,
    pub pc: usize,
    pub operation: String,
    pub procedure: String,
    pub tail_call: bool,
}
impl core::fmt::Display for DebugEvent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} depth={} {} pc={} {}",
            self.instructions, self.depth, self.source, self.pc, self.operation
        )
    }
}
/// 调试快照中的有序名称表。分页增长失败时保留已有键值。
#[derive(Clone, Default)]
pub struct DebugBindings(crate::name_table::NameTable<String>);

impl DebugBindings {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    pub fn get(&self, name: &str) -> Option<&String> {
        self.0.get(name)
    }
    pub fn contains_key(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
    pub fn values(&self) -> impl Iterator<Item = &String> {
        self.0.values()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }
    pub fn try_insert(&mut self, key: String, value: String) -> Result<Option<String>> {
        self.0
            .try_set(key, value, "Debug binding allocation failed")
    }
    pub(super) fn pop_last(&mut self) -> Option<(String, String)> {
        self.0.pop_last()
    }
}
impl core::ops::Index<&str> for DebugBindings {
    type Output = String;
    fn index(&self, name: &str) -> &String {
        self.get(name).expect("no entry found for key")
    }
}
impl core::fmt::Debug for DebugBindings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}
impl PartialEq for DebugBindings {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}
impl Eq for DebugBindings {}
impl<'a> IntoIterator for &'a DebugBindings {
    type Item = (&'a String, &'a String);
    type IntoIter = core::iter::Map<
        crate::name_table::Entries<'a, String>,
        fn(&'a (String, String)) -> Self::Item,
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0.entries().map(|(k, v)| (k, v))
    }
}
pub struct DebugBindingsIntoIter(crate::name_table::IntoEntries<String>);
impl Iterator for DebugBindingsIntoIter {
    type Item = (String, String);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.0.len(), Some(self.0.len()))
    }
}
impl ExactSizeIterator for DebugBindingsIntoIter {}
impl IntoIterator for DebugBindings {
    type Item = (String, String);
    type IntoIter = DebugBindingsIntoIter;
    fn into_iter(self) -> Self::IntoIter {
        DebugBindingsIntoIter(self.0.into_iter())
    }
}

#[derive(Clone, Debug)]
pub struct DebugFrame {
    pub index: usize,
    pub pc: usize,
    pub procedure: String,
    pub source: crate::SourceSpan,
    pub environments: Vec<DebugBindings>,
    pub operands: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct DebugSnapshot {
    pub engine: String,
    pub fiber: String,
    pub state: String,
    pub event: DebugEvent,
    pub frames: Vec<DebugFrame>,
    pub globals: DebugBindings,
    pub scheduled_procedure: String,
    pub arguments: Vec<String>,
    pub failure: String,
    pub pending: String,
    pub instructions: u64,
    pub budget_remaining: u64,
    pub max_frames: usize,
    pub handlers: usize,
    pub winds: usize,
    pub units: usize,
    pub operations: u64,
    pub cleanup_failures: usize,
    pub truncated: bool,
}
#[derive(Clone, Debug)]
pub struct Breakpoint {
    pub id: u64,
    pub source: Option<String>,
    pub line: usize,
    pub procedure: Option<String>,
}

impl DebugSnapshot {
    /// 在低内存宿主中复制快照。失败时不修改原快照，也不返回半份副本。
    pub fn try_clone(&self) -> Result<Self> {
        fn exhausted() -> Error {
            Error::allocation_failed("Cannot copy debug snapshot")
        }
        fn text(s: &str) -> Result<String> {
            snapshot_text(s).ok_or_else(exhausted)
        }
        fn items<T>(src: &[T], mut copy: impl FnMut(&T) -> Result<T>) -> Result<Vec<T>> {
            let mut result = Vec::new();
            result
                .try_reserve_exact(src.len())
                .map_err(|_| exhausted())?;
            for value in src {
                result.push(copy(value)?);
            }
            Ok(result)
        }
        fn bindings(values: &DebugBindings) -> Result<DebugBindings> {
            values
                .0
                .try_copy_with("Cannot copy snapshot bindings", |k, v| {
                    Ok((text(k)?, text(v)?))
                })
                .map(DebugBindings)
        }
        Ok(Self {
            engine: text(&self.engine)?,
            fiber: text(&self.fiber)?,
            state: text(&self.state)?,
            event: DebugEvent {
                operation: text(&self.event.operation)?,
                procedure: text(&self.event.procedure)?,
                source: self.event.source.clone(),
                ..self.event
            },
            frames: items(&self.frames, |frame| {
                Ok(DebugFrame {
                    procedure: text(&frame.procedure)?,
                    source: frame.source.clone(),
                    environments: items(&frame.environments, bindings)?,
                    operands: items(&frame.operands, |s| text(s))?,
                    ..*frame
                })
            })?,
            globals: bindings(&self.globals)?,
            scheduled_procedure: text(&self.scheduled_procedure)?,
            arguments: items(&self.arguments, |s| text(s))?,
            failure: text(&self.failure)?,
            pending: text(&self.pending)?,
            ..*self
        })
    }
}
#[derive(Clone, Debug, Default)]
pub struct Debugger {
    breakpoints: Vec<Breakpoint>,
    history: VecDeque<DebugEvent>,
    mode: DebugMode,
    trace: DebugTrace,
    origin: Option<DebugEvent>,
    sequence: u64,
    instruction_base: u64,
    pub(super) units: usize,
    pub(super) max_frames: usize,
    paused: bool,
    reason: alloc::borrow::Cow<'static, str>,
    last_stop: Option<u64>,
    last_trace: Option<u64>,
    breakpoint_location: Option<(crate::SourceName, usize, usize)>,
    pub(crate) failure: Option<Box<DebugSnapshot>>,
}
impl Debugger {
    pub(super) fn advance_submission(&mut self, instructions: u64) -> Result<()> {
        self.instruction_base =
            self.instruction_base
                .checked_add(instructions)
                .ok_or_else(|| {
                    Error::try_message(ErrorKind::Resource, "Debug instruction identity exhausted")
                })?;
        Ok(())
    }
    fn instructions(&self, current: u64) -> u64 {
        self.instruction_base.saturating_add(current)
    }
    pub fn break_at(&mut self, source: &str, line: usize) -> Result<u64> {
        if line == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Line must be positive",
            ));
        }
        self.insert_breakpoint(source, Some(line))
    }
    pub fn break_procedure(&mut self, name: &str) -> Result<u64> {
        if name.is_empty() {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Procedure name is empty",
            ));
        }
        self.insert_breakpoint(name, None)
    }

    fn insert_breakpoint(&mut self, name: &str, line: Option<usize>) -> Result<u64> {
        let id = self.sequence.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Breakpoint identity exhausted")
        })?;
        let name = snapshot_text(name)
            .ok_or_else(|| Error::allocation_failed("Breakpoint name allocation failed"))?;
        self.breakpoints
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Breakpoint list allocation failed"))?;
        let (source, procedure) = match line {
            Some(_) => (Some(name), None),
            None => (None, Some(name)),
        };
        self.breakpoints.push(Breakpoint {
            id,
            source,
            line: line.unwrap_or(0),
            procedure,
        });
        self.sequence = id;
        Ok(id)
    }
    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.breakpoints
    }
    pub fn delete(&mut self, id: u64) -> bool {
        let old = self.breakpoints.len();
        self.breakpoints.retain(|b| b.id != id);
        old != self.breakpoints.len()
    }
    pub fn clear_breakpoints(&mut self) {
        self.breakpoints.clear();
        self.breakpoint_location = None;
    }
    pub fn trace(&mut self, trace: DebugTrace) {
        self.trace = trace;
    }
    pub fn history(&self) -> &VecDeque<DebugEvent> {
        &self.history
    }
    pub fn clear_history(&mut self) {
        self.history.clear();
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn reason(&self) -> &str {
        &self.reason
    }
    pub fn failure_snapshot(&self) -> Option<&DebugSnapshot> {
        self.failure.as_deref()
    }
    pub fn pause(&mut self) {
        self.paused = true;
        self.reason = "entry".into();
    }
    pub fn resume(&mut self, mode: DebugMode, event: DebugEvent) {
        self.mode = mode;
        self.origin = Some(event);
        self.paused = false;
        self.reason = "".into();
    }
    pub(super) fn active(&self) -> bool {
        self.paused
            || self.mode != DebugMode::Continue
            || self.trace != DebugTrace::Off
            || !self.breakpoints.is_empty()
    }
    pub(super) fn submitted(&mut self) {
        debug_assert!(
            self.failure.is_none(),
            "VM must retire the old failure before submission"
        );
        self.origin = None;
        self.last_stop = None;
        self.breakpoint_location = None;
    }
    pub(super) fn failed(&mut self) {
        self.paused = false;
        self.mode = DebugMode::Continue;
    }
    pub(super) fn before(
        &mut self,
        event: DebugEvent,
        alias_breakpoint: Option<u64>,
    ) -> Result<bool> {
        if self.paused {
            return Ok(true);
        }
        let record = self.trace != DebugTrace::Off
            && self.last_trace != Some(event.instructions)
            && (self.trace == DebugTrace::Instructions || event.operation.starts_with("CALL "));
        if record && self.history.len() < 1024 {
            self.history
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Debug history allocation failed"))?;
        }
        let location = (event.source.name.clone(), event.source.line, event.depth);
        let breakpoint = (self.last_stop != Some(event.instructions))
            .then(|| {
                self.breakpoints.iter().find(|breakpoint| {
                    if let Some(procedure) = &breakpoint.procedure {
                        event.operation.starts_with("CALL ")
                            && (event.procedure == *procedure
                                || alias_breakpoint == Some(breakpoint.id))
                    } else {
                        event.source.line == breakpoint.line
                            && breakpoint
                                .source
                                .as_ref()
                                .is_some_and(|s| s == "*" || *s == event.source.name)
                            && self.breakpoint_location.as_ref() != Some(&location)
                    }
                })
            })
            .flatten();
        let reason = if let Some(breakpoint) = breakpoint {
            use core::fmt::Write;
            let mut reason = String::new();
            reason
                .try_reserve_exact("breakpoint ".len() + u64::MAX.ilog10() as usize + 1)
                .map_err(|_| Error::allocation_failed("Breakpoint reason allocation failed"))?;
            write!(reason, "breakpoint {}", breakpoint.id).expect("reserved decimal breakpoint ID");
            self.breakpoint_location = Some(location);
            Some(alloc::borrow::Cow::Owned(reason))
        } else {
            if self.breakpoint_location.as_ref() != Some(&location) {
                self.breakpoint_location = None;
            }
            self.step_reason(&event).map(alloc::borrow::Cow::Borrowed)
        };
        if let Some(reason) = reason {
            self.reason = reason;
            self.paused = true;
            self.last_stop = Some(event.instructions);
        }
        if record {
            if self.history.len() == 1024 {
                self.history.pop_front();
            }
            self.last_trace = Some(event.instructions);
            self.history.push_back(event);
        }
        Ok(self.paused)
    }

    fn step_reason(&self, event: &DebugEvent) -> Option<&'static str> {
        let origin = self.origin.as_ref()?;
        if event.instructions <= origin.instructions {
            return None;
        }
        let changed = event.depth != origin.depth || event.source != origin.source;
        match self.mode {
            DebugMode::Instruction => Some("instruction"),
            DebugMode::Step if changed => Some("step"),
            DebugMode::Next
                if changed
                    && (event.depth < origin.depth
                        || (!origin.tail_call && event.depth == origin.depth)) =>
            {
                Some("next")
            }
            DebugMode::Finish if event.depth < origin.depth => Some("finish"),
            _ => None,
        }
    }
}
impl Vm {
    fn lexical_binding_name<'a>(
        &'a self,
        op: &compiler::Op,
        function: &'a compiler::Function,
        env: &'a Value,
        environment_is_current_function: bool,
    ) -> Option<&'a str> {
        let (depth, slot) = match op {
            compiler::Op::LoadLocal(depth, slot) | compiler::Op::SetLocal(depth, slot) => {
                (*depth, *slot as usize)
            }
            _ => return None,
        };
        if depth == 0 {
            return function
                .param_slots
                .as_deref()?
                .get(slot)
                .map(String::as_str);
        }
        let mut current = env;
        let target_level = if environment_is_current_function {
            depth
        } else {
            depth - 1
        };
        for level in 0..=target_level {
            let Object::LexicalEnv { parent, names, .. } = self.heap.get_optional(current)? else {
                return None;
            };
            if level == target_level {
                return names.get(slot).map(String::as_str);
            }
            current = parent;
        }
        None
    }

    fn active_environment(&self, function: usize) -> Option<&Value> {
        self.control
            .diagnostic_frame
            .iter()
            .chain(self.control.frames.iter().rev())
            .find_map(|frame| match frame {
                Frame::Code {
                    function: current,
                    env,
                    ..
                } if *current == function => Some(env),
                _ => None,
            })
    }

    pub(super) fn attach_call_trace(&self, failure: &mut Error) {
        let Ok(mut trace) =
            <Box<_> as fallible_collections::FallibleBox<_>>::try_new(crate::CallTrace::default())
        else {
            failure.diagnostic_allocation_failed = true;
            return;
        };
        // Emergency diagnostics do not consume the exhausted execution ledger.
        for frame in self
            .control
            .diagnostic_frame
            .iter()
            .chain(self.control.frames.iter().rev())
        {
            let Frame::Code { function, ip, .. } = frame else {
                continue;
            };
            if trace.frames.len() == crate::CallTrace::LIMIT {
                trace.truncated = true;
                break;
            }
            let Some(code) = self.function_optional(*function) else {
                continue;
            };
            use crate::compiler::TraceScope;
            let name = if code.name.is_empty() {
                match code.trace_scope {
                    TraceScope::Program => "lambda",
                    TraceScope::Body => "<body>",
                    TraceScope::Interaction => "<interaction>",
                }
            } else {
                code.name.as_str()
            };
            let mut procedure = String::new();
            if trace.frames.try_reserve(1).is_err()
                || procedure.try_reserve_exact(name.len()).is_err()
            {
                trace.truncated = true;
                failure.diagnostic_allocation_failed = true;
                break;
            }
            procedure.push_str(name);
            if !code.name.is_empty() && code.trace_scope == TraceScope::Body {
                trace.named_bodies |= 1u64 << trace.frames.len();
            }
            trace.frames.push(crate::CallFrame {
                procedure,
                span: self.debug_source(*function, ip.saturating_sub(1)),
            });
        }
        failure.calls = Some(trace);
    }
    fn debug_source(&self, function: usize, pc: usize) -> crate::SourceSpan {
        self.function_optional(function)
            .and_then(|f| f.locations.get(pc))
            .cloned()
            .flatten()
            .or_else(|| {
                self.function_optional(function)
                    .and_then(|f| f.locations.iter().flatten().next().cloned())
            })
            .unwrap_or_else(|| {
                self.source
                    .as_ref()
                    .map(|s| s.span(0, 0))
                    .unwrap_or_else(|| {
                        crate::SourceSpan::synthetic_static("<synthetic>", 0, 0, 1, 1)
                    })
            })
    }
    fn debug_procedure(&self, value: &Value) -> Option<String> {
        match value {
            Value::Primitive(name) => snapshot_text(name),
            _ => match self.heap.get_optional(value) {
                Some(Object::Closure { function, .. }) => {
                    let name = &self.function(*function).name;
                    snapshot_text(if name.is_empty() { "lambda" } else { name })
                }
                _ => rendering::preview(self, value),
            },
        }
    }
    fn debug_scheduled(&self) -> Option<(&Value, impl Iterator<Item = &Value> + Clone, bool)> {
        let (procedure, pending, stack, tail) =
            if let Some((procedure, arguments)) = &self.control.pending {
                (procedure, arguments.as_slice(), &[][..], false)
            } else {
                let Frame::Code {
                    function,
                    ip,
                    stack,
                    ..
                } = self.control.frames.last()?
                else {
                    return None;
                };
                let Op::Call(count, tail) = self.function(*function).code.get(*ip)? else {
                    return None;
                };
                let first = stack.len().checked_sub(count + 1)?;
                (stack[first].first()?, &[][..], &stack[first + 1..], *tail)
            };
        Some((
            procedure,
            pending
                .iter()
                .chain(stack.iter().filter_map(|values| values.first())),
            tail,
        ))
    }
    /// 内存不足时保留程序位置和调用深度，两个文本字段留空。
    pub fn debug_event(&self) -> DebugEvent {
        self.try_debug_event()
            .unwrap_or_else(|_| self.event_position().1)
    }

    /// 不推进 VM。文本分配失败时返回资源错误，调用方可原位重试。
    pub fn try_debug_event(&self) -> Result<DebugEvent> {
        let (function, mut event) = self.event_position();
        let scheduled = self.debug_scheduled();
        event.procedure = if let Some(work) = &self.native_work {
            snapshot_text(work.name())
        } else if let Some((procedure, _, _)) = &scheduled {
            self.debug_procedure(procedure)
        } else {
            snapshot_text(
                self.function_optional(function)
                    .map(|f| f.name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("<top-level>"),
            )
        }
        .ok_or_else(|| Error::allocation_failed("Cannot allocate debug procedure"))?;
        let mut operation = rendering::Text::new();
        if self.native_work.is_some() || scheduled.is_some() {
            operation.append(format_args!("CALL {}", event.procedure))?;
        } else if let Some(owner) = self.function_optional(function) {
            if let Some(op) = owner.code.get(event.pc) {
                match self
                    .active_environment(function)
                    .and_then(|env| self.lexical_binding_name(op, owner, env, true))
                {
                    Some(name) => operation.opcode(format_args!(
                        "{}({name:?})",
                        op.descriptor().opcode
                    ))?,
                    None => operation.opcode(format_args!("{op:?}"))?,
                }
            } else {
                operation.append(format_args!("DONE"))?;
            }
        } else {
            operation.append(format_args!("DONE"))?;
        }
        event.operation = operation.value;
        Ok(event)
    }

    fn event_position(&self) -> (usize, DebugEvent) {
        let (function, pc) = self
            .control
            .diagnostic_frame
            .iter()
            .chain(self.control.frames.iter().rev())
            .find_map(|f| match f {
                Frame::Code { function, ip, .. } => Some((*function, *ip)),
                _ => None,
            })
            .unwrap_or((0, 0));
        let in_work = self.native_work.is_some();
        let pc = if in_work { pc.saturating_sub(1) } else { pc };
        (
            function,
            DebugEvent {
                instructions: self.debugger.instructions(self.stats.instructions),
                source: self.debug_source(function, pc),
                depth: self
                    .control
                    .frames
                    .iter()
                    .filter(|f| matches!(f, Frame::Code { .. }))
                    .count()
                    + usize::from(in_work && self.control.diagnostic_frame.is_some()),
                pc,
                operation: String::new(),
                procedure: String::new(),
                tail_call: if in_work {
                    self.control.diagnostic_frame.is_some()
                } else {
                    self.debug_scheduled().is_some_and(|(_, _, tail)| tail)
                },
            },
        )
    }
    pub(super) fn debug_alias_breakpoint(&self) -> Option<u64> {
        let (procedure, _, _) = self.debug_scheduled()?;
        let Object::Env { bindings, .. } = self.heap.get_optional(&self.global)? else {
            return None;
        };
        let Object::Env {
            bindings: standard, ..
        } = self.heap.get_optional(&self.standard)?
        else {
            return None;
        };
        self.debugger.breakpoints().iter().find_map(|bp| {
            let name = bp.procedure.as_deref()?;
            if bindings.get(name).and_then(Option::as_ref) == Some(procedure) {
                return Some(bp.id);
            }
            let import = self.realm.interaction_import(name)?;
            if import.syntax {
                return None;
            }
            let environment = if import.canonical.starts_with('\0') {
                bindings
            } else {
                standard
            };
            (environment.get(&import.canonical).and_then(Option::as_ref) == Some(procedure))
                .then_some(bp.id)
        })
    }
    fn debug_local_name<'a>(&'a self, slot: &'a str) -> &'a str {
        self.functions
            .iter()
            .rev()
            .find_map(|f| f.locals.get(slot))
            .map(String::as_str)
            .unwrap_or(slot)
    }
    fn snapshot_environments(
        &self,
        env: &Value,
        captured: &mut usize,
        truncated: &mut bool,
    ) -> Option<Vec<DebugBindings>> {
        let mut result = Vec::new();
        let mut current = Some(env.clone());
        for _ in 0..16 {
            let Some(env) = current.take() else {
                break;
            };
            if env == self.global {
                break;
            }
            match self.heap.get(&env) {
                Ok(Object::Env { parent, bindings }) => {
                    let mut locals = DebugBindings::new();
                    for (slot, (name, value)) in bindings.iter().enumerate() {
                        if slot >= 128 || *captured >= 2048 {
                            *truncated = true;
                            break;
                        }
                        *captured += 1;
                        locals
                            .try_insert(
                                snapshot_text(self.debug_local_name(name))?,
                                self.snapshot_binding_preview(value.as_ref())?,
                            )
                            .ok()?;
                    }
                    result.try_reserve(1).ok()?;
                    result.push(locals);
                    current = parent.clone();
                }
                Ok(Object::LexicalEnv {
                    parent,
                    slots,
                    names,
                }) => {
                    let mut locals = DebugBindings::new();
                    for (slot, (name, value)) in names.iter().zip(slots.iter()).enumerate() {
                        if slot >= 128 || *captured >= 2048 {
                            *truncated = true;
                            break;
                        }
                        *captured += 1;
                        locals
                            .try_insert(
                                snapshot_text(self.debug_local_name(name))?,
                                self.snapshot_binding_preview(value.as_ref())?,
                            )
                            .ok()?;
                    }
                    result.try_reserve(1).ok()?;
                    result.push(locals);
                    current = Some(parent.clone());
                }
                _ => break,
            }
        }
        if current.as_ref().is_some_and(|env| env != &self.global) {
            *truncated = true;
        }
        Some(result)
    }
    fn fill_snapshot(&self, failure: Option<&Error>, snapshot: &mut DebugSnapshot) -> Option<()> {
        let frames = &mut snapshot.frames;
        let mut captured = 0;
        let truncated = &mut snapshot.truncated;
        for frame in self
            .control
            .diagnostic_frame
            .iter()
            .chain(self.control.frames.iter().rev())
        {
            if let Frame::Code {
                function,
                ip,
                env,
                stack,
            } = frame
            {
                if frames.len() >= 128 || captured >= 2048 {
                    *truncated = true;
                    break;
                }
                frames.try_reserve(1).ok()?;
                let environments = self.snapshot_environments(env, &mut captured, truncated)?;
                let mut operands = Vec::new();
                for bundle in stack {
                    if operands.len() >= 128 || captured >= 2048 {
                        *truncated = true;
                        break;
                    }
                    operands.try_reserve(1).ok()?;
                    let mut operand = String::new();
                    operand.try_reserve(2).ok()?;
                    operand.push('[');
                    for value in bundle {
                        if captured >= 2048 {
                            *truncated = true;
                            break;
                        }
                        captured += 1;
                        let preview = rendering::preview(self, value)?;
                        operand.try_reserve(preview.len().checked_add(3)?).ok()?;
                        if operand.len() > 1 {
                            operand.push_str(", ");
                        }
                        operand.push_str(&preview);
                    }
                    operand.push(']');
                    operands.push(operand);
                }
                let pc = if self.native_work.is_some() && frames.is_empty() {
                    ip.saturating_sub(1)
                } else {
                    *ip
                };
                frames.push(DebugFrame {
                    index: frames.len(),
                    pc,
                    procedure: snapshot_text(if self.function(*function).name.is_empty() {
                        "<top-level>"
                    } else {
                        &self.function(*function).name
                    })?,
                    source: if frames.is_empty() {
                        failure
                            .and_then(|error| error.span.as_deref())
                            .cloned()
                            .unwrap_or_else(|| self.debug_source(*function, pc))
                    } else {
                        self.debug_source(*function, pc)
                    },
                    environments,
                    operands,
                });
            }
        }
        let globals = &mut snapshot.globals;
        if let Ok(Object::Env { bindings, .. }) = self.heap.get(&self.global) {
            for (name, value) in bindings.iter().filter(|(n, _)| !n.starts_with('\0')) {
                if globals.len() >= 4096 {
                    *truncated = true;
                    break;
                }
                globals
                    .try_insert(
                        snapshot_text(name)?,
                        self.snapshot_binding_preview(value.as_ref())?,
                    )
                    .ok()?;
            }
        }
        for (name, binding) in self.realm.interaction_imports() {
            if globals.len() >= 4096 {
                *truncated = true;
                break;
            }
            if !binding.syntax {
                let value = if binding.canonical.starts_with('\0') {
                    self.lookup(&self.global, &binding.canonical)
                } else {
                    self.standard_procedure(&binding.canonical)
                };
                if let Ok(value) = value {
                    globals
                        .try_insert(snapshot_text(name)?, rendering::preview(self, &value)?)
                        .ok()?;
                }
            }
        }
        Some(())
    }
    pub fn debug_snapshot(&self, failure: Option<&Error>) -> DebugSnapshot {
        let header = self.snapshot_header(failure, Self::snapshot_failure_text(failure));
        self.complete_snapshot(failure, header)
    }

    /// 只读取当前事件、状态、待调用参数和计数。跳过调用帧及全局绑定，
    /// 适合只需轻量诊断的宿主。返回值的 truncated 只表示头部本身有缺失。
    pub fn debug_snapshot_header(&self, failure: Option<&Error>) -> DebugSnapshot {
        self.snapshot_header(failure, Self::snapshot_failure_text(failure))
            .0
    }

    fn snapshot_failure_text(failure: Option<&Error>) -> Option<String> {
        match failure {
            Some(error) => snapshot_format(format_args!("{error}")),
            None => Some(String::new()),
        }
    }

    pub(super) fn snapshot_with_failure(
        &self,
        failure: Option<&Error>,
        failure_text: String,
    ) -> DebugSnapshot {
        let header = self.snapshot_header(failure, Some(failure_text));
        self.complete_snapshot(failure, header)
    }

    fn snapshot_header(
        &self,
        failure: Option<&Error>,
        failure_text: Option<String>,
    ) -> (DebugSnapshot, bool) {
        let mut truncated = false;
        let failure_text = snapshot_field(failure_text, &mut truncated);
        let scheduled = self.debug_scheduled();
        #[cfg(feature = "std")]
        let pending = self.host_wait.as_ref().map_or_else(
            || snapshot_text("none"),
            |token| {
                snapshot_format(format_args!(
                    "remaining-nanos={}",
                    token.remaining().as_nanos()
                ))
            },
        );
        #[cfg(not(feature = "std"))]
        let pending = snapshot_text("none");
        let pending = snapshot_field(pending, &mut truncated);
        let mut event = self.debug_event();
        truncated |= event.operation.is_empty();
        if failure.is_some() {
            event.operation = snapshot_field(snapshot_text("ERROR"), &mut truncated);
            event.tail_call = false;
        }
        if let Some(span) = failure.and_then(|error| error.span.as_ref()) {
            event.source = span.as_ref().clone();
        }
        let mut argument_limit = false;
        let arguments = scheduled
            .as_ref()
            .map(|(_, arguments, _)| {
                let mut previews = Vec::new();
                for value in arguments.clone() {
                    if previews.len() == 128 {
                        argument_limit = true;
                        break;
                    }
                    if previews.try_reserve(1).is_err() {
                        truncated = true;
                        break;
                    }
                    let Some(text) = rendering::preview(self, value) else {
                        truncated = true;
                        break;
                    };
                    previews.push(text);
                }
                previews
            })
            .unwrap_or_default();
        #[cfg(feature = "std")]
        let (engine, fiber, operations, cleanup_failures) = (
            snapshot_format(format_args!(
                "engine@{:p}",
                triomphe::Arc::as_ptr(&self.operation_identity.engine)
            )),
            snapshot_format(format_args!(
                "fiber@{:p}",
                triomphe::Arc::as_ptr(&self.operation_identity.fiber)
            )),
            self.operation_serial,
            self.cleanup_failure_count,
        );
        #[cfg(not(feature = "std"))]
        let (engine, fiber, operations, cleanup_failures) = (
            snapshot_format(format_args!("vm@{:x}", self.roots.identity())),
            snapshot_format(format_args!("vm@{:x}", self.roots.identity())),
            0,
            0,
        );
        let state = if self.running { "RUNNING" } else { "SUCCEEDED" };
        #[cfg(feature = "std")]
        let state = if self.host_wait.is_some() && failure.is_none() {
            "WAITING"
        } else {
            state
        };
        let mut snapshot = DebugSnapshot {
            engine: snapshot_field(engine, &mut truncated),
            fiber: snapshot_field(fiber, &mut truncated),
            state: snapshot_field(snapshot_text(state), &mut truncated),
            event,
            frames: Vec::new(),
            globals: DebugBindings::new(),
            scheduled_procedure: snapshot_field(
                scheduled.as_ref().map_or_else(
                    || snapshot_text("none"),
                    |(p, _, _)| self.debug_procedure(p),
                ),
                &mut truncated,
            ),
            arguments,
            failure: failure_text,
            pending,
            instructions: self.debugger.instructions(self.stats.instructions),
            budget_remaining: self
                .limits
                .instructions
                .saturating_sub(self.stats.instructions),
            max_frames: self.stats.max_frames.max(self.debugger.max_frames),
            handlers: self
                .control
                .dynamic
                .iter()
                .filter(|d| matches!(d.kind, DynamicKind::Handler(_)))
                .count(),
            winds: self
                .control
                .dynamic
                .iter()
                .filter(|d| matches!(d.kind, DynamicKind::Wind { .. }))
                .count(),
            units: self.debugger.units,
            operations,
            cleanup_failures,
            truncated,
        };
        let allocation_failed = snapshot.truncated;
        snapshot.truncated |= argument_limit;
        (snapshot, allocation_failed)
    }
    fn complete_snapshot(
        &self,
        failure: Option<&Error>,
        (mut snapshot, allocation_failed): (DebugSnapshot, bool),
    ) -> DebugSnapshot {
        if !allocation_failed && self.fill_snapshot(failure, &mut snapshot).is_none() {
            snapshot.truncated = true;
        }
        snapshot
    }
    fn snapshot_binding_preview(&self, value: Option<&Value>) -> Option<String> {
        match value {
            Some(value) => rendering::preview(self, value),
            None => snapshot_text("#<uninitialized>"),
        }
    }
    pub fn debug_preview(&self, value: &crate::Root) -> Result<String> {
        rendering::preview(self, &self.roots.get(value)?)
            .ok_or_else(|| Error::allocation_failed("Debug preview allocation failed"))
    }
    fn debug_value(&self, name: &str, frame: usize) -> Result<Value> {
        let mut active = self
            .control
            .diagnostic_frame
            .iter()
            .chain(self.control.frames.iter().rev())
            .filter_map(|frame| match frame {
                Frame::Code { function, env, .. } => Some((*function, env)),
                _ => None,
            });
        let active_count = active.clone().count();
        let count = if active_count == 0 {
            self.control.debug_failure_frames.len()
        } else {
            active_count
        };
        if frame >= count.max(1) {
            return Err(Error::try_message(ErrorKind::Range, "Unknown frame"));
        }
        let mut environment = active
            .nth(frame)
            .map(|(_, env)| env)
            .or_else(|| {
                self.control
                    .debug_failure_frames
                    .get(frame)
                    .map(|(_, env)| env)
            })
            .unwrap_or(&self.global);
        loop {
            match self.heap.get(environment) {
                Ok(Object::Env { parent, bindings }) => {
                    for (slot, value) in bindings.iter() {
                        if slot == name || self.debug_local_name(slot) == name {
                            return value.clone().ok_or_else(|| {
                                Error::try_message(ErrorKind::Uninitialized, "Uninitialized binding")
                            });
                        }
                    }
                    let Some(parent) = parent else {
                        break;
                    };
                    environment = parent;
                }
                Ok(Object::LexicalEnv {
                    parent,
                    slots,
                    names,
                }) => {
                    for (slot, value) in names.iter().zip(slots.iter()) {
                        if slot == name || self.debug_local_name(slot) == name {
                            return value.clone().ok_or_else(|| {
                                Error::try_message(ErrorKind::Uninitialized, "Uninitialized binding")
                            });
                        }
                    }
                    environment = parent;
                }
                _ => break,
            }
        }
        for (local, binding) in self.realm.interaction_imports() {
            if local == name {
                return self
                    .lookup(&self.global, &binding.canonical)
                    .or_else(|_| self.standard_procedure(&binding.canonical));
            }
        }
        Err(Error::try_message(
            ErrorKind::Unbound,
            "Variable does not exist",
        ))
    }
    fn debug_parameters(&self, slots: &[String]) -> Result<String> {
        let mut text = String::new();
        for (i, slot) in slots.iter().enumerate() {
            let name = self.debug_local_name(slot);
            let separator = if i == 0 { "" } else { ", " };
            text.try_reserve(name.len().saturating_add(separator.len()))
                .map_err(|_| Error::allocation_failed("Cannot allocate debug parameters"))?;
            text.push_str(separator);
            text.push_str(name);
        }
        Ok(text)
    }
    fn describe_debug_closure(&self, value: &Value) -> Result<String> {
        let Some(Object::Closure { function, env }) = self.heap.get_optional(value) else {
            return Ok(String::new());
        };
        let function = self.function(*function);
        let parameters = self.debug_parameters(&function.params)?;
        let rest = function
            .rest
            .as_ref()
            .map(|slot| self.debug_local_name(slot))
            .unwrap_or("null");
        let mut text = rendering::Text::new();
        text.append(format_args!(
            "closure {} parameters=[{parameters}] rest={rest}\n",
            function.name
        ))?;
        let mut current = env;
        let mut scope = Vec::<(&str, &Option<Value>)>::new();
        for depth in 0..16 {
            if current == &self.global {
                break;
            }
            scope.clear();
            let next_parent = match self.heap.get_optional(current) {
                Some(Object::Env { parent, bindings }) => {
                    for (slot, binding) in bindings.iter().take(128) {
                        let name = self.debug_local_name(slot);
                        match scope.binary_search_by(|(key, _)| key.cmp(&name)) {
                            Ok(i) => scope[i].1 = binding,
                            Err(i) => {
                                scope.try_reserve(1).map_err(|_| {
                                    Error::allocation_failed("Cannot allocate captured scope")
                                })?;
                                scope.insert(i, (name, binding));
                            }
                        }
                    }
                    parent.as_ref()
                }
                Some(Object::LexicalEnv {
                    parent,
                    slots,
                    names,
                }) => {
                    for (slot, binding) in names.iter().zip(slots.iter()).take(128) {
                        let name = self.debug_local_name(slot);
                        match scope.binary_search_by(|(key, _)| key.cmp(&name)) {
                            Ok(i) => scope[i].1 = binding,
                            Err(i) => {
                                scope.try_reserve(1).map_err(|_| {
                                    Error::allocation_failed("Cannot allocate captured scope")
                                })?;
                                scope.insert(i, (name, binding));
                            }
                        }
                    }
                    Some(parent)
                }
                _ => break,
            };
            text.append(format_args!("captured-scope={depth}\n"))?;
            for &(name, binding) in scope.iter().take(32) {
                let value = self
                    .snapshot_binding_preview(binding.as_ref())
                    .ok_or_else(|| Error::allocation_failed("Cannot format captured binding"))?;
                text.append(format_args!("  {name} = {value}\n"))?;
            }
            if text.units > 32768 {
                text.append(format_args!("...\n"))?;
                break;
            }
            let Some(parent) = next_parent else {
                break;
            };
            current = parent;
        }
        Ok(text.value)
    }
    pub fn inspect(&self, name: &str, frame: usize) -> Result<String> {
        let value = self.debug_value(name, frame)?;
        match self.heap.get_optional(&value) {
            Some(Object::Closure { .. }) => self.describe_debug_closure(&value),
            Some(Object::CaseClosure(clauses)) => {
                let mut text = rendering::Text::new();
                text.append(format_args!("case-lambda\n"))?;
                for clause in clauses {
                    if text.units > 32768 {
                        text.append(format_args!("...\n"))?;
                        break;
                    }
                    text.append(format_args!("{}", self.describe_debug_closure(clause)?))?;
                }
                Ok(text.value)
            }
            _ => rendering::describe(self, &value),
        }
    }
    pub fn disassemble(&self, name: &str) -> Result<Vec<String>> {
        let selected = if name.is_empty() {
            self.control.frames.iter().rev().find_map(|f| match f {
                Frame::Code {
                    function, env, ..
                } => Some((*function, env.clone())),
                _ => None,
            })
        } else {
            self.debug_value(name, 0)
                .ok()
                .and_then(|v| match self.heap.get(&v) {
                    Ok(Object::Closure { function, env }) => Some((*function, env.clone())),
                    _ => None,
                })
        };
        if !name.is_empty() && selected.is_none() {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Expected a Scheme closure",
            ));
        }
        let (selected, selected_env) = selected
            .map(|(function, env)| (function, Some(env)))
            .or_else(|| {
                self.control
                    .last_code
                    .map(|function| (function, self.active_environment(function).cloned()))
            })
            .ok_or_else(|| Error::try_message(ErrorKind::State, "No compiled code"))?;
        let function = self.function(selected);
        let parameters = self.debug_parameters(&function.params)?;
        let mut rows = Vec::new();
        rows.try_reserve_exact(1 + function.code.len().min(4096))
            .map_err(|_| Error::allocation_failed("Cannot allocate disassembly rows"))?;
        let mut header = rendering::Text::new();
        header.append(format_args!(
            "procedure={} parameters=[{parameters}]",
            function.name
        ))?;
        rows.push(header.value);
        for (pc, op) in function.code.iter().take(4096).enumerate() {
            let mut row = rendering::Text::new();
            row.append(format_args!("{pc:04} {} ", self.debug_source(selected, pc)))?;
            match selected_env
                .as_ref()
                .and_then(|env| self.lexical_binding_name(op, function, env, false))
            {
                Some(name) => row.opcode(format_args!(
                    "{}({name:?})",
                    op.descriptor().opcode
                ))?,
                None => row.opcode(format_args!("{op:?}"))?,
            }
            rows.push(row.value);
        }
        Ok(rows)
    }
}
