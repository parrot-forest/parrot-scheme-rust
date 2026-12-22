use crate::{
    Error, ErrorKind, Number, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::{Bundle, Vm, return_bundle},
};
use alloc::{string::String, vec, vec::Vec};

pub(crate) const LIMIT: usize = 1_048_576;

#[derive(Clone, Debug)]
pub(crate) struct Port {
    pub reader_byte: usize,
    pub reader_line: usize,
    pub reader_column: usize,
    pub reader_cr: bool,
    pub file: Option<usize>,
    pub buffer_mode: Option<String>,
    pub data: Vec<u32>,
    pub position: usize,
    pub textual: bool,
    pub input: bool,
    pub output: bool,
    pub closed: bool,
    standard: bool,
    pub(crate) host: Option<usize>,
    transcoder: Option<Value>,
    pub(crate) backing: Option<Value>,
    decoder: crate::codecs::Decoder,
    pub(crate) encoder_first: bool,
    pub exhausted: bool,
    pub custom: Option<Vec<Value>>,
    pub revision: u64,
    ahead: Vec<u32>,
    pub(crate) duplex: Option<alloc::boxed::Box<DuplexCursor>>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct DuplexCursor {
    pub(crate) fetched: u64,
    delivered: u64,
    writing: bool,
    ends: alloc::collections::VecDeque<u64>,
    text_marks: alloc::collections::VecDeque<Bookmark>,
}
/// Only the heap owns the cookie. Copying or abandoning a cursor snapshot
/// cannot run a variable number of symbol reference-count releases.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Bookmark {
    Object(usize),
    Cell(usize),
}
impl Bookmark {
    fn capture(heap: &mut crate::heap::Heap, value: &Value) -> Result<Self> {
        if let Value::Object(id) = value {
            return Ok(Self::Object(*id));
        }
        let Value::Object(id) = heap.alloc(Object::Pair(value.clone(), Value::Nil, false))? else {
            unreachable!("heap publication returns an object handle");
        };
        Ok(Self::Cell(id))
    }
    fn root(self) -> Value {
        match self {
            Self::Object(id) | Self::Cell(id) => Value::Object(id),
        }
    }
    fn cookie(self, heap: &crate::heap::Heap) -> Result<Value> {
        match self {
            Self::Object(id) => Ok(Value::Object(id)),
            Self::Cell(id) => match heap.get(&Value::Object(id))? {
                Object::Pair(value, _, false) => Ok(value.clone()),
                _ => Err(Error::try_message(
                    ErrorKind::State,
                    "Invalid port bookmark",
                )),
            },
        }
    }
}
fn snapshot_error(_: alloc::collections::TryReserveError) -> Error {
    Error::allocation_failed("Port snapshot allocation failed")
}
pub(crate) fn snapshot_slice<T: Clone>(values: &[T]) -> Result<Vec<T>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(values.len())
        .map_err(snapshot_error)?;
    copy.extend_from_slice(values);
    Ok(copy)
}
fn snapshot_queue<T: Clone>(
    values: &alloc::collections::VecDeque<T>,
) -> Result<alloc::collections::VecDeque<T>> {
    let mut copy = alloc::collections::VecDeque::new();
    copy.try_reserve_exact(values.len())
        .map_err(snapshot_error)?;
    copy.extend(values.iter().cloned());
    Ok(copy)
}
fn snapshot_mode(mode: &str) -> Result<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(mode.len()).map_err(snapshot_error)?;
    copy.push_str(mode);
    Ok(copy)
}
impl Port {
    fn snapshot(&self) -> Result<Self> {
        let duplex = if let Some(cursor) = &self.duplex {
            let copy = DuplexCursor {
                fetched: cursor.fetched,
                delivered: cursor.delivered,
                writing: cursor.writing,
                ends: snapshot_queue(&cursor.ends)?,
                text_marks: snapshot_queue(&cursor.text_marks)?,
            };
            Some(
                <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(copy)
                    .map_err(|_| Error::allocation_failed("Port snapshot allocation failed"))?,
            )
        } else {
            None
        };
        Ok(Self {
            reader_byte: self.reader_byte,
            reader_line: self.reader_line,
            reader_column: self.reader_column,
            reader_cr: self.reader_cr,
            file: self.file,
            buffer_mode: self.buffer_mode.as_deref().map(snapshot_mode).transpose()?,
            data: snapshot_slice(&self.data)?,
            position: self.position,
            textual: self.textual,
            input: self.input,
            output: self.output,
            closed: self.closed,
            standard: self.standard,
            host: self.host,
            transcoder: self.transcoder.clone(),
            backing: self.backing.clone(),
            decoder: self.decoder.clone(),
            encoder_first: self.encoder_first,
            exhausted: self.exhausted,
            custom: self.custom.as_deref().map(snapshot_slice).transpose()?,
            revision: self.revision,
            ahead: snapshot_slice(&self.ahead)?,
            duplex,
        })
    }
    pub(crate) fn enable_duplex(&mut self) -> Result<()> {
        self.duplex = Some(
            <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(
                DuplexCursor::default(),
            )
            .map_err(|_| Error::allocation_failed("Port cursor allocation failed"))?,
        );
        Ok(())
    }
    pub(crate) fn bookmarks_mut(&mut self) -> Option<&mut alloc::collections::VecDeque<Bookmark>> {
        self.duplex.as_mut().map(|d| &mut d.text_marks)
    }
    pub(crate) fn first_text_mark(&self) -> Option<Bookmark> {
        self.duplex.as_ref()?.text_marks.front().copied()
    }
    pub(crate) fn save_bookmark(
        &mut self,
        heap: &mut crate::heap::Heap,
        cookie: &Value,
    ) -> Result<()> {
        let marks = self
            .bookmarks_mut()
            .ok_or_else(|| fail("Expected a textual duplex cursor"))?;
        marks
            .try_reserve(1)
            .map_err(|_| Error::try_message(ErrorKind::Resource, "Port bookmark limit exceeded"))?;
        marks.push_back(Bookmark::capture(heap, cookie)?);
        Ok(())
    }
    pub(crate) fn trace_bookmarks(
        &self,
        start: usize,
        out: &mut impl crate::gc_work::TraceSink<Value>,
    ) -> Option<usize> {
        let marks = &self.duplex.as_ref()?.text_marks;
        let end = start.saturating_add(32).min(marks.len());
        out.extend(marks.range(start..end).map(|mark| mark.root()));
        (end < marks.len()).then_some(end)
    }
    pub(crate) fn rewindable_custom(&self) -> bool {
        self.input
            && self.output
            && self
                .custom
                .as_ref()
                .is_some_and(|h| h[2] != Value::Boolean(false) && h[3] != Value::Boolean(false))
    }
    pub fn new(data: Vec<u32>, textual: bool, input: bool, output: bool) -> Self {
        Self {
            reader_byte: 0,
            reader_line: 1,
            reader_column: 1,
            reader_cr: false,
            file: None,
            buffer_mode: None,
            data,
            position: 0,
            textual,
            input,
            output,
            closed: false,
            standard: false,
            host: None,
            transcoder: None,
            backing: None,
            decoder: crate::codecs::Decoder::default(),
            encoder_first: true,
            exhausted: false,
            custom: None,
            revision: 0,
            ahead: Vec::new(),
            duplex: None,
        }
    }
    pub fn bytes(&self) -> usize {
        (self.data.capacity() + self.ahead.capacity()) * core::mem::size_of::<u32>()
            + self.duplex.as_ref().map_or(0, |d| {
                core::mem::size_of::<DuplexCursor>()
                    + d.ends.capacity() * core::mem::size_of::<u64>()
                    + d.text_marks.capacity() * core::mem::size_of::<Bookmark>()
            })
    }
    pub fn buffered_bytes(&self) -> usize {
        (self.data.len() + self.ahead.len()) * core::mem::size_of::<u32>()
            + self.duplex.as_ref().map_or(0, |d| {
                core::mem::size_of::<DuplexCursor>()
                    + d.ends.len() * core::mem::size_of::<u64>()
                    + d.text_marks.len() * core::mem::size_of::<Value>()
            })
    }
    fn decoded_end(&self) -> u64 {
        self.duplex.as_ref().map_or(0, |d| {
            d.fetched - (self.data.len() - self.position) as u64 - self.decoder.prefetched_bytes()
        })
    }
    fn remember_scalar(&mut self, scalar: u32) -> Result<()> {
        let end = self.decoded_end();
        self.ahead.try_reserve(1).map_err(|_| {
            Error::try_message(ErrorKind::Resource, "Port lookahead limit exceeded")
        })?;
        if let Some(d) = &mut self.duplex {
            d.ends.try_reserve(1).map_err(|_| {
                Error::try_message(ErrorKind::Resource, "Port lookahead limit exceeded")
            })?;
            d.ends.push_back(end);
        }
        self.ahead.push(scalar);
        Ok(())
    }
    fn deliver_scalar(&mut self) {
        let end = self.decoded_end();
        if let Some(d) = &mut self.duplex {
            d.delivered = d.ends.pop_front().unwrap_or(end);
        }
        if !self.ahead.is_empty() {
            self.ahead.remove(0);
        }
    }
    pub fn roots(&self, out: &mut impl crate::gc_work::TraceSink<Value>) {
        out.extend(self.transcoder.iter().cloned());
        out.extend(self.backing.iter().cloned());
        if let Some(handlers) = &self.custom {
            out.extend_from_slice(handlers);
        }
    }
}
pub(crate) const NAMES: &[&str] = &[
    "port?",
    "input-port?",
    "output-port?",
    "textual-port?",
    "binary-port?",
    "port-eof?",
    "eof-object",
    "eof-object?",
    "current-input-port",
    "current-output-port",
    "current-error-port",
    "standard-input-port",
    "standard-output-port",
    "standard-error-port",
    "close-port",
    "close-input-port",
    "close-output-port",
    "port-has-port-position?",
    "port-has-set-port-position!?",
    "port-position",
    "set-port-position!",
    "open-string-input-port",
    "open-bytevector-input-port",
    "get-char",
    "lookahead-char",
    "read-char",
    "peek-char",
    "get-u8",
    "lookahead-u8",
    "get-string-n",
    "get-string-n!",
    "get-string-all",
    "get-line",
    "get-datum",
    "read",
    "get-bytevector-n",
    "get-bytevector-n!",
    "get-bytevector-some",
    "get-bytevector-all",
    "put-char",
    "put-string",
    "put-datum",
    "put-u8",
    "put-bytevector",
    "flush-output-port",
    "output-port-buffer-mode",
    "buffer-mode?",
    "transcoded-port",
    "port-transcoder",
];
pub(crate) const INTERNAL: &[&str] = &[
    "%port-collection-limit",
    "%file-buffer-mode!",
    "%open-output-port",
    "%extract-output-port",
    "%transcoded-encode",
    "%transcoded-unread",
    "%transcoded-after-write",
    "%transcoded-owner",
    "%transcoded-token",
    "%transcoded-check",
    "%transcoded-read-state",
    "%transcoded-byte",
    "%transcoded-need",
    "%port-look",
    "%port-custom-peek",
    "%port-read-atom",
    "%port-read-failure",
    "%port-sequence",
    "%port-account",
    "%port-depth",
    "%port-token-size",
    "%port-token-start",
    "%port-token-step",
    "%port-token-bytes",
    "%port-token-result",
];
fn fail(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn arity(a: &[Value], min: usize, max: usize) -> Result<()> {
    if a.len() < min || a.len() > max {
        Err(Error::try_message(
            ErrorKind::Arity,
            "Port argument count mismatch",
        ))
    } else {
        Ok(())
    }
}
pub(crate) fn port(vm: &Vm, value: &Value) -> Result<Port> {
    port_ref(vm, value)?.snapshot()
}
pub(crate) fn port_ref<'a>(vm: &'a Vm, value: &Value) -> Result<&'a Port> {
    match vm.heap.get(value) {
        Ok(Object::Port(p)) => Ok(p),
        _ => Err(fail("Expected port")),
    }
}
fn check(p: &Port, input: bool, textual: bool) -> Result<()> {
    if p.closed || p.textual != textual || if input { !p.input } else { !p.output } {
        Err(fail("Closed port, wrong direction or port kind"))
    } else {
        Ok(())
    }
}
fn integer(vm: &Vm, v: &Value, max: usize) -> Result<usize> {
    vm.charge_work(1)?;
    vm.number_ref(v)?
        .as_index(max)
        .map_err(|_| fail("Invalid port index"))
}
fn read_count(vm: &Vm, value: &Value) -> Result<Option<usize>> {
    use num_traits::{Signed, ToPrimitive};
    let count = vm.number_ref(value)?.integer_ref()?;
    if count.is_negative() {
        return Err(fail("Read count must be nonnegative"));
    }
    // An oversized request reads to EOF subject to the actual result limit.
    Ok(count.to_usize().filter(|n| *n <= LIMIT))
}
fn input_string_snapshot(vm: &Vm, source: &Value) -> Result<Vec<u32>> {
    let Ok(Object::String(chars, _)) = vm.heap.get(source) else {
        return Err(fail("Expected string"));
    };
    // The source snapshot and the managed port store are charged separately.
    let bytes = 16 + (chars.len() as u64).saturating_mul(4);
    crate::runtime_costs::reserve(vm, 0, bytes)?;
    let mut units = Vec::new();
    units
        .try_reserve_exact(chars.len())
        .map_err(|_| Error::allocation_failed("Input string snapshot allocation failed"))?;
    for chunk in chars.chunks(64) {
        vm.charge_work(0)?;
        units.extend(chunk.iter().copied().map(u32::from));
    }
    Ok(units)
}
fn collect_port_buffer<T>(units: impl ExactSizeIterator<Item = T>) -> Result<Vec<T>> {
    let mut data = Vec::new();
    data.try_reserve_exact(units.len())
        .map_err(|_| Error::allocation_failed("Port buffer allocation failed"))?;
    data.extend(units);
    Ok(data)
}
fn character(v: &Value) -> Result<char> {
    if let Value::Character(c) = v {
        Ok(*c)
    } else {
        Err(fail("Expected character"))
    }
}
fn number(vm: &mut Vm, n: usize) -> Result<Value> {
    vm.num(Number::Exact(num_rational::BigRational::from_integer(
        n.into(),
    )))
}
fn ret(v: Value) -> Result<Action> {
    Action::return_values([v])
}
// Port procedures taking an explicit port have at least one argument slot.
fn return_port_result(args: &mut Bundle, result: Value) -> Action {
    args.truncate(1);
    args[0] = result;
    Action::Return(core::mem::take(args))
}
pub(crate) fn result_data(vm: &mut Vm, data: &[u32], textual: bool) -> Result<Value> {
    if textual {
        vm.heap.alloc(Object::String(
            collect_port_buffer(
                data.iter()
                    .map(|c| char::from_u32(*c).expect("port scalar")),
            )?,
            true,
        ))
    } else {
        vm.heap.alloc(Object::Bytevector(
            collect_port_buffer(data.iter().map(|c| *c as u8))?,
            true,
        ))
    }
}
pub(crate) fn reset(vm: &mut Vm) -> Result<()> {
    vm.invalidate_vm_collection();
    #[cfg(feature = "std")]
    vm.acquire_owned_channels()?;
    let mut ports = Vec::new();
    let mut binary = Vec::new();
    ports
        .try_reserve_exact(3)
        .map_err(|_| Error::allocation_failed("Current ports allocation failed"))?;
    binary
        .try_reserve_exact(3)
        .map_err(|_| Error::allocation_failed("Standard ports allocation failed"))?;
    for i in 0..3 {
        let raw = standard(vm, i)?;
        let tx = vm.native_transcoder.clone();
        let textual = transcode(vm, &raw, &tx)?;
        ports.push(textual);
    }
    for i in 0..3 {
        binary.push(standard(vm, i)?);
    }
    vm.current_ports = ports;
    vm.standard_ports = binary;
    vm.interaction_input = None;
    Ok(())
}

/// 惰性初始化当前/标准端口：未执行端口 I/O 的共享模式 VM 可完全避免 6 个端口对象分配。
#[inline]
pub(crate) fn ensure_ports(vm: &mut Vm) -> Result<()> {
    if vm.current_ports.is_empty() {
        reset(vm)?;
    }
    Ok(())
}
/// An already delivered command prefix survives fallible buffer/port work.
/// A changed port or revision means another reader took ownership of the stream.
pub(crate) struct InteractionInput {
    pub(crate) port: Value,
    prefix: String,
    revision: u64,
}

fn commit_command_position(vm: &mut Vm, value: &Value, position: usize) -> Result<u64> {
    let Object::Port(current) = vm.heap.get(value)? else {
        return Err(fail("Expected port"));
    };
    let revision = current
        .revision
        .checked_add(1)
        .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Port revision limit exceeded"))?;
    if position > current.data.len() {
        return Err(Error::try_message(
            ErrorKind::State,
            "Invalid command input position",
        ));
    }
    // Position/revision alone change: no snapshot, allocation or byte accounting.
    let exhausted = current.exhausted;
    vm.heap.set_port_cursor(value, position, exhausted)?;
    Ok(revision)
}

pub(crate) fn interaction_line(vm: &mut Vm) -> Result<Option<String>> {
    if vm.current_ports.is_empty() {
        reset(vm)?;
    }
    let value = vm.current_ports[0].clone();
    let mut p = port(vm, &value)?;
    check(&p, true, true)?;
    if callbacks(vm, &p)? {
        return Err(fail("Interactive command input must be a host stream"));
    }
    let mut input = vm
        .interaction_input
        .take()
        .filter(|input| input.port == value && input.revision == p.revision)
        .unwrap_or_else(|| InteractionInput {
            port: value.clone(),
            prefix: String::new(),
            revision: p.revision,
        });
    let mut retry = true;
    let result = (|| {
        loop {
            fill(vm, &value, &mut p, 1)?;
            let Some(c) = p.data.get(p.position).copied() else {
                return Ok(if input.prefix.is_empty() {
                    None
                } else {
                    Some(core::mem::take(&mut input.prefix))
                });
            };
            if c == crate::codecs::BAD {
                commit_command_position(vm, &value, p.position + 1)?;
                retry = false;
                return Err(Error::try_message(
                    ErrorKind::Io,
                    "Invalid UTF-8 command input",
                ));
            }
            if c == 10 {
                commit_command_position(vm, &value, p.position + 1)?;
                return Ok(Some(core::mem::take(&mut input.prefix)));
            }
            let ch = char::from_u32(c).ok_or_else(|| fail("Invalid input scalar"))?;
            let required = input.prefix.len().saturating_add(ch.len_utf8());
            if required > vm.limits.source_bytes {
                commit_command_position(vm, &value, p.position + 1)?;
                retry = false;
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Input line exceeds source limit",
                ));
            }
            if required > input.prefix.capacity() {
                let capacity = input
                    .prefix
                    .capacity()
                    .saturating_mul(2)
                    .max(8)
                    .max(required)
                    .min(vm.limits.source_bytes);
                input
                    .prefix
                    .try_reserve_exact(capacity - input.prefix.len())
                    .map_err(|_| {
                        Error::allocation_failed("Interactive command buffer allocation failed")
                    })?;
            }
            // Reserve the complete scalar before committing its input position.
            input.revision = commit_command_position(vm, &value, p.position + 1)?;
            p.position += 1;
            input.prefix.push(ch);
        }
    })();
    if result.is_err() && retry {
        // fill may have durably buffered the next scalar without consuming it.
        if let Ok(Object::Port(current)) = vm.heap.get(&value) {
            input.revision = current.revision;
            vm.interaction_input = Some(input);
        }
    }
    result
}

fn standard(vm: &mut Vm, index: usize) -> Result<Value> {
    let mut p = Port::new(Vec::new(), false, index == 0, index != 0);
    p.standard = true;
    p.host = Some(index);
    #[cfg(feature = "std")]
    if vm.owned_channels.is_some() {
        p.custom = Some(collect_port_buffer(
            [
                if index == 0 {
                    Value::Primitive("%owned-read")
                } else {
                    Value::Boolean(false)
                },
                if index == 0 {
                    Value::Boolean(false)
                } else {
                    Value::Primitive("%owned-write")
                },
                Value::Boolean(false),
                Value::Boolean(false),
                Value::Boolean(false),
            ]
            .into_iter(),
        )?);
    }
    vm.heap.alloc(Object::Port(p))
}
pub(crate) fn store(vm: &mut Vm, value: &Value, mut p: Port) -> Result<()> {
    let revision = match vm.heap.get(value)? {
        Object::Port(current) => current.revision,
        _ => return Err(fail("Expected port")),
    };
    p.revision = revision
        .checked_add(1)
        .ok_or_else(|| Error::try_message(ErrorKind::Resource, "Port revision limit exceeded"))?;
    vm.heap.replace(value, Object::Port(p))
}
pub(crate) fn io_failure(
    vm: &mut Vm,
    p: Value,
    kind: &str,
    fields: Vec<Value>,
    lexical: bool,
) -> Result<Action> {
    if lexical {
        return lexical_failure(vm, p, "Invalid datum in input port");
    }
    Ok(Action::RaiseCoded(
        io_condition(vm, p, kind, fields)?,
        ErrorKind::Io,
    ))
}

fn io_condition(vm: &mut Vm, p: Value, kind: &str, mut fields: Vec<Value>) -> Result<Value> {
    let parts = if matches!(kind, "&i/o-decoding" | "&i/o-encoding") {
        fields
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("I/O condition fields allocation failed"))?;
        fields.insert(0, p);
        crate::vm::return_bundle([vm.condition(kind, fields)?])?
    } else {
        crate::vm::return_bundle([
            vm.condition("&i/o-port", crate::vm::return_bundle([p])?)?,
            vm.condition(kind, fields)?,
        ])?
    };
    vm.compound_condition(parts)
}

pub(crate) fn reader_message(
    source: &str,
    line: usize,
    column: usize,
    kind: ErrorKind,
    message: &str,
) -> Result<String> {
    use core::fmt::Write;
    let mut out = String::new();
    // usize has at most 20 decimal digits on the supported targets.
    out.try_reserve_exact(
        source
            .len()
            .saturating_add(message.len())
            .saturating_add(kind.code().len())
            .saturating_add(52),
    )
    .map_err(|_| Error::allocation_failed("Reader condition message allocation failed"))?;
    write!(out, "{source}:{line}:{column} [{}] {message}", kind.code())
        .expect("reserved string capacity");
    Ok(out)
}

pub(crate) fn lexical_failure(vm: &mut Vm, port: Value, message: &str) -> Result<Action> {
    let mut chars = Vec::new();
    chars
        .try_reserve_exact(message.chars().count())
        .map_err(|_| Error::allocation_failed("Reader condition message allocation failed"))?;
    chars.extend(message.chars());
    let text = vm.heap.alloc(Object::String(chars, false))?;
    lexical_condition(vm, port, text)
}

fn lexical_condition(vm: &mut Vm, port: Value, text: Value) -> Result<Action> {
    if let Ok(p) = port_ref(vm, &port) {
        vm.raised_span = Some(crate::SourceSpan::synthetic_static(
            "<input-port>",
            p.reader_byte,
            p.reader_byte,
            p.reader_line,
            p.reader_column,
        ));
    }
    let parts = crate::vm::return_bundle([
        vm.condition("&lexical", Vec::new())?,
        vm.condition("&i/o-read", Vec::new())?,
        vm.condition("&i/o-port", crate::vm::return_bundle([port])?)?,
        vm.condition("&message", crate::vm::return_bundle([text])?)?,
    ])?;
    let condition = vm.compound_condition(parts)?;
    Ok(Action::RaiseCoded(condition, ErrorKind::Reader))
}
fn write_data(vm: &mut Vm, value: &Value, data: &[u32], textual: bool) -> Result<Action> {
    check(port_ref(vm, value)?, false, textual)?;
    vm.charge(data.len() as u64)?;
    let p = port_ref(vm, value)?;
    if p.custom.is_some() {
        let buffer = result_data(vm, data, textual)?;
        return custom_write(vm, value, buffer, 0..data.len());
    }
    if let Some(tx) = &p.transcoder {
        let tx = crate::codecs::transcoder(vm, tx)?;
        let mut first = p.encoder_first;
        let backing = p
            .backing
            .clone()
            .ok_or_else(|| fail("Expected transcoded port backing"))?;
        let raw = port_ref(vm, &backing)?;
        if raw.custom.is_some() {
            let text = result_data(vm, data, true)?;
            return crate::custom_ports::scheme(
                vm,
                "%transcoded-write",
                return_bundle([value.clone(), backing, text])?,
            );
        }
        let host = raw.host;
        for &c in data {
            let was_first = first;
            let mut buffer = [0; 6];
            let bytes = match crate::codecs::encode(c, &tx, &mut first, &mut buffer) {
                Ok(bytes) => bytes,
                Err(cp) => {
                    return io_failure(
                        vm,
                        value.clone(),
                        "&i/o-encoding",
                        return_bundle([Value::Character(
                            char::from_u32(cp).expect("encoder scalar"),
                        )])?,
                        false,
                    );
                }
            };
            // The JVM consumes the BOM before the sink attempts its first byte.
            if was_first && !first {
                vm.heap.start_port_encoder(value)?;
            }
            if let Some(index) = host {
                vm.host_write(value.clone(), output_stream(index), bytes)?;
            } else {
                for &byte in bytes {
                    vm.heap.write_port_units(
                        &backing,
                        &[u32::from(byte)],
                        vm.limits.heap_bytes / 4,
                    )?;
                }
            }
        }
    } else if let Some(index) = p.host {
        let bytes = collect_port_buffer(data.iter().map(|b| *b as u8))?;
        vm.host_write(value.clone(), output_stream(index), &bytes)?;
    } else {
        vm.heap
            .write_port_units(value, data, vm.limits.heap_bytes / 4)?;
    }
    ret(Value::Unspecified)
}

fn output_stream(index: usize) -> crate::HostStream {
    if index == 2 {
        crate::HostStream::Error
    } else {
        crate::HostStream::Output
    }
}
fn transcode(vm: &mut Vm, value: &Value, tx: &Value) -> Result<Value> {
    crate::codecs::transcoder(vm, tx)?;
    let mut raw = port(vm, value)?;
    if raw.closed || raw.textual {
        return Err(fail("Expected open binary port"));
    }
    let mut p = Port::new(Vec::new(), true, raw.input, raw.output);
    p.file = raw.file;
    if raw.rewindable_custom() {
        p.enable_duplex()?;
    }
    p.buffer_mode = raw.buffer_mode.as_deref().map(snapshot_mode).transpose()?;
    p.transcoder = Some(tx.clone());
    p.backing = Some(if raw.custom.is_some() || raw.host.is_some() {
        vm.heap.alloc(Object::Port(raw.snapshot()?))?
    } else {
        value.clone()
    });
    let result = vm.heap.alloc(Object::Port(p))?;
    raw.closed = true;
    store(vm, value, raw)?;
    Ok(result)
}
/// 解码错误作为内部事件缓冲；只有读取到该位置时才向 Scheme 抛出。
fn fill(vm: &mut Vm, value: &Value, p: &mut Port, count: usize) -> Result<()> {
    let mut fetched = 0;
    if p.host.is_some() && p.input {
        compact_stream(p);
        while p.data.len() - p.position < count && !p.exhausted {
            host_byte(vm, value, p, &mut fetched)?;
        }
        store(vm, value, p.snapshot()?)?;
        vm.host_input.commit(fetched);
        return Ok(());
    }
    let Some(backing) = p.backing.clone() else {
        return Ok(());
    };
    if !p.input || p.exhausted {
        return Ok(());
    }
    let tx = crate::codecs::transcoder(vm, p.transcoder.as_ref().expect("transcoded port"))?;
    let mut raw = port(vm, &backing)?;
    if raw.host.is_some() {
        compact_stream(p);
    }
    while p.data.len() - p.position < count {
        vm.charge(1)?;
        if raw.host.is_some() {
            compact_stream(&mut raw);
        }
        match crate::codecs::next_stream(
            vm,
            &raw.data,
            &mut raw.position,
            &tx,
            &mut p.decoder,
            raw.host.is_none() || raw.exhausted,
        )? {
            crate::codecs::Step::Need => {
                // 当解码器长时间忽略字节时分批确认，以便宿主可以持续流式输入。
                if fetched >= p.data.len().saturating_mul(4).max(4096) {
                    vm.heap
                        .replace_input_ports((&backing, raw.snapshot()?), (value, p.snapshot()?))?;
                    vm.host_input.commit(fetched);
                    fetched = 0;
                }
                host_byte(vm, value, &mut raw, &mut fetched)?;
            }
            crate::codecs::Step::Unit(c) => {
                if p.data.len() >= vm.limits.heap_bytes / 4 {
                    return Err(Error::try_message(
                        ErrorKind::Resource,
                        "Decoded port buffer limit exceeded",
                    ));
                }
                p.data.try_reserve(1).map_err(snapshot_error)?;
                p.data.push(c);
            }
            crate::codecs::Step::End => {
                // The decoded port now owns this EOF until its reader consumes it.
                raw.exhausted = false;
                p.exhausted = true;
                break;
            }
        }
    }
    vm.heap
        .replace_input_ports((&backing, raw), (value, p.snapshot()?))?;
    vm.host_input.commit(fetched);
    Ok(())
}
fn read_unit(vm: &mut Vm, value: Value, name: &str) -> Result<Action> {
    let p = port_ref(vm, &value)?;
    let eof_query = name == "port-eof?";
    let consume = matches!(name, "read-char" | "get-char" | "get-u8");
    let textual = if eof_query {
        p.textual
    } else {
        !matches!(name, "get-u8" | "lookahead-u8")
    };
    check(p, true, textual)?;
    if callbacks(vm, p)? {
        return if eof_query {
            crate::custom_ports::scheme(vm, "%custom-eof", crate::vm::return_bundle([value])?)
        } else {
            crate::custom_ports::scheme(
                vm,
                "%stream-unit",
                crate::vm::return_bundle([value, Value::Boolean(consume)])?,
            )
        };
    }
    if p.host.is_some() || p.backing.is_some() {
        let mut pending = p.snapshot()?;
        fill(vm, &value, &mut pending, 1)?;
    }
    let p = port_ref(vm, &value)?;
    let unit = p.data.get(p.position).copied();
    if unit == Some(crate::codecs::BAD) {
        vm.heap
            .set_port_cursor(&value, p.position + 1, p.exhausted)?;
        return io_failure(vm, value, "&i/o-decoding", vec![], false);
    }
    if eof_query {
        return ret(Value::Boolean(unit.is_none()));
    }
    let position = p.position;
    let exhausted = p.exhausted;
    let Some(c) = unit else {
        let result = ret(vm.eof.clone())?;
        if consume && exhausted {
            vm.heap.set_port_cursor(&value, position, false)?;
        }
        return Ok(result);
    };
    let result = if textual {
        Value::Character(char::from_u32(c).expect("port scalar"))
    } else {
        number(vm, c as usize)?
    };
    let result = ret(result)?;
    if consume {
        vm.heap.set_port_cursor(&value, position + 1, exhausted)?;
    }
    Ok(result)
}

/// 先分片寻找行尾或解码错误，再按实际行长分配结果。
/// 执行期间端口保持在起点，回收器通过 PendingWork 的根访问该端口。
pub(crate) struct MemoryLine {
    pub(crate) port: Value,
    start: usize,
    length: usize,
    next_position: Option<usize>,
    chars: Vec<char>,
}

impl MemoryLine {
    const CHUNK: usize = 256;

    fn read(vm: &mut Vm, port: Value, start: usize) -> Result<Action> {
        let mut line = Self {
            port,
            start,
            length: 0,
            next_position: None,
            chars: Vec::new(),
        };
        loop {
            if let Some(value) = line.advance(vm)? {
                return value.into_action();
            }
            if vm.is_running() {
                return Ok(Action::Work(crate::native_work::PendingWork::MemoryLine(
                    line,
                )));
            }
        }
    }

    pub(crate) fn advance(
        &mut self,
        vm: &mut Vm,
    ) -> Result<Option<crate::native_work::WorkResult>> {
        use crate::native_work::WorkResult;
        if self.next_position.is_none() {
            let offset = self.start + self.length;
            let remaining = &port_ref(vm, &self.port)?.data[offset..];
            // 多看限额后的一个标量，区分刚好到行尾和确实超过限额。
            let count = remaining
                .len()
                .min(Self::CHUNK)
                .min(LIMIT - self.length + 1);
            let stop = remaining[..count]
                .iter()
                .position(|&unit| unit == 10 || unit == crate::codecs::BAD);
            let marker = stop.map(|index| remaining[index]);
            let newline = marker == Some(10);
            let end_of_input = count == remaining.len();
            let consumed = stop.unwrap_or(count);
            vm.charge((consumed + usize::from(stop.is_some())) as u64)?;
            if marker == Some(crate::codecs::BAD) {
                vm.heap
                    .set_port_cursor(&self.port, offset + consumed + 1, false)?;
                let condition = io_condition(vm, self.port.clone(), "&i/o-decoding", Vec::new())?;
                return Ok(Some(WorkResult::RaiseCoded(condition, ErrorKind::Io)));
            }
            self.length += consumed;
            if self.length > LIMIT {
                vm.heap
                    .set_port_cursor(&self.port, self.start + self.length, false)?;
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Line exceeds limit",
                ));
            }
            if !newline && !end_of_input {
                return Ok(None);
            }
            if self.length == 0 && !newline {
                return Ok(Some(WorkResult::Value(vm.eof.clone())));
            }
            self.next_position = Some(self.start + self.length + usize::from(newline));
            self.chars
                .try_reserve_exact(self.length)
                .map_err(snapshot_error)?;
        }

        let from = self.start + self.chars.len();
        let end = (from + Self::CHUNK).min(self.start + self.length);
        let data = &port_ref(vm, &self.port)?.data[from..end];
        self.chars.extend(
            data.iter()
                .map(|&unit| char::from_u32(unit).expect("string port scalar")),
        );
        if self.chars.len() < self.length {
            return Ok(None);
        }
        let value = vm
            .heap
            .alloc(Object::String(core::mem::take(&mut self.chars), true))?;
        let result = crate::vm::return_bundle([value])?;
        vm.heap
            .set_port_cursor(&self.port, self.next_position.expect("line end"), false)?;
        Ok(Some(WorkResult::Values(result)))
    }
}

fn read_line(vm: &mut Vm, value: Value, mut p: Port) -> Result<Action> {
    let mut data = Vec::new();
    loop {
        fill(vm, &value, &mut p, 1)?;
        let Some(unit) = p.data.get(p.position).copied() else {
            p.exhausted = false;
            store(vm, &value, p)?;
            return if data.is_empty() {
                ret(vm.eof.clone())
            } else {
                let result = result_data(vm, &data, true)?;
                ret(result)
            };
        };
        p.position += 1;
        vm.charge(1)?;
        if unit == crate::codecs::BAD {
            store(vm, &value, p)?;
            return io_failure(vm, value, "&i/o-decoding", vec![], false);
        }
        if unit == 10 {
            store(vm, &value, p)?;
            let result = result_data(vm, &data, true)?;
            return ret(result);
        }
        // EOF和换行优先于限额；普通超限字符已被消费。
        if data.len() == LIMIT {
            store(vm, &value, p)?;
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Line exceeds limit",
            ));
        }
        if data.len() >= vm.limits.heap_bytes / 4 || data.try_reserve(1).is_err() {
            store(vm, &value, p)?;
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Line buffer exceeds heap limit",
            ));
        }
        data.push(unit);
    }
}
// 宿主流不支持 seek；只保留未消费的前瞻，不累积整个会话的输入。
fn compact_stream(p: &mut Port) {
    if p.position == p.data.len() {
        p.data.clear();
        p.position = 0;
    } else if p.position >= 4096 {
        p.data.drain(..p.position);
        p.position = 0;
    }
}
fn host_byte(vm: &mut Vm, requested: &Value, raw: &mut Port, fetched: &mut usize) -> Result<()> {
    vm.charge(1)?;
    let byte = if let Some(&byte) = vm.host_input.bytes.get(*fetched) {
        Some(byte)
    } else if vm.host_input.eof {
        None
    } else if let Some(host) = vm.host_io.clone() {
        vm.host_input.bytes.try_reserve(1).map_err(snapshot_error)?;
        let mut byte = [0];
        match host.read(&mut byte) {
            Ok(0) => {
                vm.host_input.eof = true;
                None
            }
            Ok(1) => {
                vm.host_input.bytes.push_back(byte[0]);
                Some(byte[0])
            }
            Ok(_) => {
                return Err(Error::try_message(
                    ErrorKind::Host,
                    "Host read exceeded buffer size",
                ));
            }
            Err(cause) => return Err(vm.host_failure(requested.clone(), true, cause)),
        }
    } else {
        None
    };
    if let Some(byte) = byte {
        if raw.data.len() >= vm.limits.heap_bytes / 4 {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Host input buffer limit exceeded",
            ));
        }
        raw.data.try_reserve(1).map_err(snapshot_error)?;
        raw.data.push(u32::from(byte));
    } else {
        raw.exhausted = true;
    }
    *fetched += 1;
    vm.cancellation.check()
}

fn callbacks(vm: &Vm, p: &Port) -> Result<bool> {
    Ok(p.custom.is_some()
        || p.backing
            .as_ref()
            .map(|b| port_ref(vm, b).map(|raw| raw.custom.is_some()))
            .transpose()?
            .unwrap_or(false))
}
fn transcoded_call(vm: &mut Vm, name: &str, a: &[Value]) -> Result<Action> {
    let n = match name {
        "%transcoded-check" | "%transcoded-read-state" | "%transcoded-after-write" => 2,
        "%transcoded-need" => 2,
        "%transcoded-encode" => 3,
        "%transcoded-byte" => 3,
        _ => 1,
    };
    arity(a, n, n)?;
    let mut p = port(vm, &a[0])?;
    #[cfg(feature = "std")]
    if matches!(name, "%transcoded-read-state" | "%transcoded-encode") {
        vm.note_owned_port(&a[0])?;
    }
    if p.closed {
        return Err(fail("Closed transcoded port"));
    }
    let tx = crate::codecs::transcoder(
        vm,
        p.transcoder
            .as_ref()
            .ok_or_else(|| fail("Expected transcoded port"))?,
    )?;
    if matches!(
        name,
        "%transcoded-byte" | "%transcoded-check" | "%transcoded-after-write"
    ) && vm.number(&a[1])?.as_integer()? != p.revision.into()
    {
        return Err(fail(
            "Transcoded port changed during callback or continuation reentry",
        ));
    }
    let value = match name {
        "%transcoded-unread" => match &p.duplex {
            Some(d) if !d.writing => vm.num(Number::Exact(
                num_rational::BigRational::from_integer((d.fetched - d.delivered).into()),
            ))?,
            _ => Value::Boolean(false),
        },
        "%transcoded-after-write" => {
            p.decoder.after_write();
            *p.duplex
                .as_deref_mut()
                .ok_or_else(|| fail("Expected duplex cursor"))? = DuplexCursor {
                writing: true,
                ..DuplexCursor::default()
            };
            p.data.clear();
            p.position = 0;
            p.ahead.clear();
            p.exhausted = false;
            store(vm, &a[0], p)?;
            Value::Unspecified
        }
        "%transcoded-owner" => p
            .backing
            .ok_or_else(|| fail("Transcoded port has no owner"))?,
        "%transcoded-token" => vm.num(Number::Exact(num_rational::BigRational::from_integer(
            p.revision.into(),
        )))?,
        "%transcoded-check" => {
            store(vm, &a[0], p)?;
            Value::Unspecified
        }
        "%transcoded-encode" => {
            check(&p, false, true)?;
            let c = character(&a[1])?;
            let mut buffer = [0; 6];
            if a[2] != Value::Boolean(false) {
                p.encoder_first = vm.number(&a[2])?.as_integer()? == 0.into();
            }
            let bytes =
                match crate::codecs::encode(c as u32, &tx, &mut p.encoder_first, &mut buffer) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return io_failure(
                            vm,
                            a[0].clone(),
                            "&i/o-encoding",
                            return_bundle([a[1].clone()])?,
                            false,
                        );
                    }
                };
            let mut bytes = snapshot_slice(bytes)?;
            if tx.kind == crate::codecs::Codec::Utf16
                && p.duplex.is_some()
                && p.decoder.little_endian()
            {
                for unit in bytes.chunks_exact_mut(2) {
                    unit.swap(0, 1);
                }
            }
            let result = vm.heap.alloc(Object::Bytevector(bytes, true))?;
            store(vm, &a[0], p)?;
            result
        }
        "%transcoded-read-state" => {
            check(&p, true, true)?;
            if let Some(d) = &mut p.duplex {
                d.writing = false;
            }
            let next = if let Some(c) = p.ahead.first().copied() {
                crate::codecs::Step::Unit(c)
            } else {
                crate::codecs::next_stream(
                    vm,
                    &p.data,
                    &mut p.position,
                    &tx,
                    &mut p.decoder,
                    p.exhausted,
                )?
            };
            let result = match next {
                crate::codecs::Step::Need => Value::Boolean(false),
                crate::codecs::Step::End => {
                    if a[1].truth() {
                        p.exhausted = false;
                        let end = p.decoded_end();
                        if let Some(d) = &mut p.duplex {
                            d.delivered = end;
                        }
                    }
                    vm.eof.clone()
                }
                crate::codecs::Step::Unit(c) => {
                    if a[1].truth() || c == crate::codecs::BAD {
                        p.deliver_scalar();
                    } else if p.ahead.is_empty() {
                        p.remember_scalar(c)?;
                    }
                    if c == crate::codecs::BAD {
                        p.ahead.clear();
                        store(vm, &a[0], p)?;
                        return io_failure(vm, a[0].clone(), "&i/o-decoding", vec![], false);
                    }
                    Value::Character(char::from_u32(c).expect("decoder scalar"))
                }
            };
            if p.position >= 4096 {
                p.data.drain(..p.position);
                p.position = 0;
            }
            store(vm, &a[0], p)?;
            result
        }
        "%transcoded-byte" => {
            if a[2] == vm.eof {
                vm.heap.set_port_cursor(&a[0], p.position, true)?;
            } else {
                let unit = integer(vm, &a[2], 255)? as u32;
                vm.heap.push_port_decoded_unit(&a[0], p.revision, unit)?;
            }
            Value::Unspecified
        }
        "%transcoded-need" => {
            vm.heap.reserve_port_decoded_unit(&a[0], p.revision)?;
            Value::Unspecified
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown transcoded operation",
            ));
        }
    };
    ret(value)
}
pub(crate) fn write_text(vm: &mut Vm, value: Option<Value>, text: &str) -> Result<Action> {
    let value = match value {
        Some(port) => port,
        None => {
            ensure_ports(vm)?;
            vm.current_ports[1].clone()
        }
    };
    let data = output_units(vm, text.chars().count(), text.chars().map(u32::from))?;
    write_data(vm, &value, &data, true)
}
fn output_units(vm: &Vm, count: usize, units: impl Iterator<Item = u32>) -> Result<Vec<u32>> {
    let bytes = count
        .checked_mul(core::mem::size_of::<u32>())
        .ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port output workspace limit exceeded")
        })?;
    crate::runtime_costs::reserve(vm, count as u64, bytes as u64)?;
    let mut data = Vec::new();
    data.try_reserve_exact(count)
        .map_err(|_| Error::allocation_failed("Port output workspace allocation failed"))?;
    data.extend(units);
    Ok(data)
}
fn custom_write(
    vm: &mut Vm,
    port: &Value,
    buffer: Value,
    range: core::ops::Range<usize>,
) -> Result<Action> {
    if range.is_empty() {
        return ret(Value::Unspecified);
    }
    let start = number(vm, range.start)?;
    let end = number(vm, range.end)?;
    crate::custom_ports::scheme(
        vm,
        "%custom-write",
        return_bundle([port.clone(), buffer, start, end])?,
    )
}
fn output_range(vm: &Vm, len: usize, indices: &[Value]) -> Result<core::ops::Range<usize>> {
    let start = indices.first().map_or(Ok(0), |v| integer(vm, v, len))?;
    let remaining = len - start;
    let count = indices
        .get(1)
        .map_or(Ok(remaining), |v| integer(vm, v, remaining))?;
    Ok(start..start + count)
}
fn account_reader_character(p: &mut Port, c: char) {
    p.reader_byte = p.reader_byte.saturating_add(c.len_utf8());
    match c {
        '\r' => {
            p.reader_line += 1;
            p.reader_column = 1;
        }
        '\n' | '\u{85}' if p.reader_cr => {}
        '\n' | '\u{85}' | '\u{2028}' => {
            p.reader_line += 1;
            p.reader_column = 1;
        }
        _ => p.reader_column += 1,
    }
    p.reader_cr = c == '\r';
}
// The VM has already obtained this scalar through %stream-peek, including callback revision checks.
pub(crate) fn consume_reader_character(vm: &mut Vm, value: &Value, c: char) -> Result<()> {
    let mut p = port(vm, value)?;
    check(&p, true, true)?;
    if !p.ahead.is_empty() {
        if p.ahead[0] != c as u32 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Reader lookahead changed",
            ));
        }
        p.deliver_scalar();
    } else {
        if p.data.get(p.position) != Some(&(c as u32)) {
            return Err(Error::try_message(
                ErrorKind::State,
                "Reader lookahead changed",
            ));
        }
        p.position += 1;
    }
    if p.position >= 4096 && p.position >= p.data.len() / 2 {
        p.data.drain(..p.position);
        p.position = 0;
    }
    account_reader_character(&mut p, c);
    if let Some(marks) = p.bookmarks_mut() {
        marks.pop_front();
    }
    store(vm, value, p)
}
fn reader_call(vm: &mut Vm, name: &str, a: &mut Bundle) -> Result<Action> {
    if matches!(
        name,
        "%port-token-start" | "%port-token-step" | "%port-token-bytes" | "%port-token-result"
    ) {
        return crate::port_token::call(vm, name, a);
    }
    let count = match name {
        "%port-sequence" => 4,
        "%port-account" | "%port-token-size" => 3,
        _ => 2,
    };
    arity(a, count, count)?;
    if name == "%port-custom-peek" {
        let result = reader_call(vm, "%port-look", a)?;
        if !matches!(&result, Action::Return(values) if values == &[Value::Boolean(false)]) {
            return Ok(result);
        }
        let p = port_ref(vm, &a[0])?;
        if p.textual && p.rewindable_custom() {
            return crate::custom_ports::scheme(vm, "%custom-marked-peek", core::mem::take(a));
        }
        let callback = p
            .custom
            .as_ref()
            .and_then(|handlers| handlers.first())
            .cloned()
            .ok_or_else(|| fail("Expected custom input callback"))?;
        let offset = integer(vm, &a[1], vm.limits.source_bytes)?;
        let token = vm.num(Number::Exact(num_rational::BigRational::from_integer(
            p.revision.into(),
        )))?;
        let buffer = vm.heap.alloc(Object::String(
            collect_port_buffer(['\0'].into_iter())?,
            true,
        ))?;
        let zero = number(vm, 0)?;
        let one = number(vm, 1)?;
        let args = crate::vm::return_bundle([buffer.clone(), zero, one])?;
        vm.push_frame(crate::vm::Frame::ReaderPeek {
            owner: a[0].clone(),
            offset,
            token,
            buffer,
        })?;
        return Ok(Action::Apply(callback, args));
    }
    let value = match name {
        "%port-depth" => {
            vm.number(&a[1])?
                .as_index(vm.limits.syntax_depth)
                .map_err(|_| {
                    Error::try_message(
                        ErrorKind::Restriction,
                        "Datum or comment nesting limit exceeded",
                    )
                })?;
            Value::Unspecified
        }
        "%port-account" | "%port-token-size" => {
            let old = integer(vm, &a[1], usize::MAX)?;
            let added = if let Value::Character(c) = a[2] {
                if name == "%port-account" {
                    c.len_utf8()
                } else {
                    c.len_utf16()
                }
            } else {
                0
            };
            let total = old.saturating_add(added);
            if name == "%port-account" {
                if let Value::Character(c) = a[2] {
                    let mut p = port(vm, &a[0])?;
                    account_reader_character(&mut p, c);
                    store(vm, &a[0], p)?;
                }
            }
            if total
                > if name == "%port-account" {
                    vm.limits.source_bytes
                } else {
                    65536
                }
            {
                return Err(Error::try_message(
                    if name == "%port-token-size" {
                        ErrorKind::Restriction
                    } else {
                        ErrorKind::Resource
                    },
                    "Port reader source or token size limit exceeded",
                ));
            }
            number(vm, total)?
        }
        "%port-read-failure" => {
            if !matches!(vm.heap.get(&a[1]), Ok(Object::String(_, _))) {
                return Err(fail("Expected string"));
            }
            return lexical_condition(vm, a[0].clone(), a[1].clone());
        }
        "%port-read-atom" => {
            let Object::String(chars, _) = vm.heap.get(&a[1])? else {
                return Err(fail("Expected string"));
            };
            let text = crate::reader::port_text(chars.iter().copied(), &vm.cancellation)?.0;
            return crate::port_token::atom(vm, a[0].clone(), &text);
        }
        "%port-sequence" => {
            let kind = integer(vm, &a[1], 2)?;
            let items = vm.elements(&a[2])?;
            match kind {
                0 => vm.list(&items, a[3].clone(), true)?,
                1 if a[3] == Value::Nil => vm.heap.alloc(Object::Vector(items.into(), true))?,
                2 if a[3] == Value::Nil => {
                    let mut data = Vec::new();
                    for item in &items {
                        let byte = match integer(vm, item, 255) {
                            Ok(n) => n as u8,
                            Err(e) if matches!(e.kind, ErrorKind::Assertion | ErrorKind::Type) => {
                                return lexical_failure(
                                    vm,
                                    a[0].clone(),
                                    "Bytevector literal requires exact octets",
                                );
                            }
                            Err(e) => return Err(e),
                        };
                        data.try_reserve(1).map_err(|_| {
                            Error::allocation_failed("Bytevector literal storage unavailable")
                        })?;
                        data.push(byte);
                    }
                    vm.heap.alloc(Object::Bytevector(data, true))?
                }
                _ => return io_failure(vm, a[0].clone(), "&i/o-read", vec![], true),
            }
        }
        "%port-look" => {
            let mut p = port(vm, &a[0])?;
            check(&p, true, true)?;
            let offset = integer(vm, &a[1], vm.limits.source_bytes)?;
            if p.custom.is_some() {
                if let Some(c) = p.data.get(p.position + offset) {
                    Value::Character(char::from_u32(*c).expect("port scalar"))
                } else if p.exhausted {
                    vm.eof.clone()
                } else {
                    Value::Boolean(false)
                }
            } else if p
                .backing
                .as_ref()
                .map(|v| port_ref(vm, v).map(|p| p.custom.is_some()))
                .transpose()?
                .unwrap_or(false)
            {
                let tx =
                    crate::codecs::transcoder(vm, p.transcoder.as_ref().expect("transcoded port"))?;
                while p.ahead.len() <= offset {
                    if let Some(d) = &mut p.duplex {
                        d.writing = false;
                    }
                    match crate::codecs::next_stream(
                        vm,
                        &p.data,
                        &mut p.position,
                        &tx,
                        &mut p.decoder,
                        p.exhausted,
                    )? {
                        crate::codecs::Step::Unit(c) => {
                            if c == crate::codecs::BAD {
                                if p.ahead.is_empty() {
                                    p.deliver_scalar();
                                }
                                store(vm, &a[0], p)?;
                                return io_failure(
                                    vm,
                                    a[0].clone(),
                                    "&i/o-decoding",
                                    vec![],
                                    false,
                                );
                            }
                            p.remember_scalar(c)?;
                        }
                        crate::codecs::Step::End => {
                            store(vm, &a[0], p)?;
                            return ret(vm.eof.clone());
                        }
                        crate::codecs::Step::Need => {
                            store(vm, &a[0], p)?;
                            return ret(Value::Boolean(false));
                        }
                    }
                }
                let result =
                    Value::Character(char::from_u32(p.ahead[offset]).expect("decoder scalar"));
                store(vm, &a[0], p)?;
                result
            } else {
                fill(vm, &a[0], &mut p, offset + 1)?;
                match p.data.get(p.position + offset) {
                    Some(c) if *c == crate::codecs::BAD => {
                        return io_failure(vm, a[0].clone(), "&i/o-decoding", vec![], false);
                    }
                    Some(c) => Value::Character(char::from_u32(*c).expect("port scalar")),
                    None => vm.eof.clone(),
                }
            }
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown port reader operation",
            ));
        }
    };
    ret(value)
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, mut a: Bundle) -> Result<Action> {
    call_retained(vm, name, &mut a)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, a: &mut Bundle) -> Result<Action> {
    if name == "%port-collection-limit" {
        arity(a, 0, 0)?;
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Port read exceeds limit",
        ));
    }
    if name == "%file-buffer-mode!" {
        arity(a, 2, 2)?;
        let mut p = port(vm, &a[0])?;
        let Value::Symbol(mode) = &a[1] else {
            return Err(fail("Expected buffer mode"));
        };
        p.buffer_mode = Some(snapshot_mode(mode)?);
        let file = p.file;
        store(vm, &a[0], p)?;
        vm.files.finish_port(file, false);
        return ret(Value::Unspecified);
    }
    if name.starts_with("%port-") {
        return reader_call(vm, name, a);
    }
    if name.starts_with("%transcoded-") {
        return transcoded_call(vm, name, a);
    }
    match name {
        "eof-object" => {
            arity(a, 0, 0)?;
            return ret(vm.eof.clone());
        }
        "eof-object?" => {
            arity(a, 1, 1)?;
            return ret(Value::Boolean(a[0] == vm.eof));
        }
        "port?" | "input-port?" | "output-port?" | "textual-port?" | "binary-port?" => {
            arity(a, 1, 1)?;
            if matches!(name, "textual-port?" | "binary-port?") {
                let p = port_ref(vm, &a[0])?;
                return ret(Value::Boolean(if name == "textual-port?" {
                    p.textual
                } else {
                    !p.textual
                }));
            }
            let yes = port_ref(vm, &a[0]).is_ok_and(|p| match name {
                "input-port?" => p.input,
                "output-port?" => p.output,
                "textual-port?" => p.textual,
                "binary-port?" => !p.textual,
                _ => true,
            });
            return ret(Value::Boolean(yes));
        }
        "buffer-mode?" => {
            arity(a, 1, 1)?;
            return ret(Value::Boolean(
                matches!(&a[0], Value::Symbol(s) if matches!(s.as_ref(), "none" | "line" | "block")),
            ));
        }
        "current-input-port"
        | "standard-input-port"
        | "current-output-port"
        | "standard-output-port"
        | "current-error-port"
        | "standard-error-port" => {
            arity(a, 0, 0)?;
            let index = if name.contains("input") {
                0
            } else if name.contains("output") {
                1
            } else {
                2
            };
            return if name.starts_with("standard-") {
                ret(standard(vm, index)?)
            } else {
                ensure_ports(vm)?;
                ret(vm.current_ports[index].clone())
            };
        }
        "open-string-input-port" | "open-bytevector-input-port" => {
            let textual = name == "open-string-input-port";
            arity(a, 1, if textual { 1 } else { 2 })?;
            let data = if textual {
                input_string_snapshot(vm, &a[0])?
            } else {
                let Ok(Object::Bytevector(bytes, _)) = vm.heap.get(&a[0]) else {
                    return Err(fail("Expected bytevector"));
                };
                collect_port_buffer(bytes.iter().copied().map(u32::from))?
            };
            let p = vm
                .heap
                .alloc(Object::Port(Port::new(data, textual, true, false)))?;
            let p = if let Some(tx) = a.get(1).filter(|v| **v != Value::Boolean(false)) {
                transcode(vm, &p, tx)?
            } else {
                p
            };
            return ret(p);
        }
        "transcoded-port" => {
            arity(a, 2, 2)?;
            let p = transcode(vm, &a[0], &a[1])?;
            let file = port_ref(vm, &p)?.file;
            vm.files.finish_port(file, true);
            return ret(p);
        }
        "%open-output-port" => {
            arity(a, 1, 1)?;
            let p = vm.heap.alloc(Object::Port(Port::new(
                Vec::new(),
                a[0].truth(),
                false,
                true,
            )))?;
            return ret(p);
        }
        _ => {}
    }
    let optional = matches!(name, "read" | "read-char" | "peek-char");
    let value = if optional {
        arity(a, 0, 1)?;
        match a.first() {
            Some(port) => port.clone(),
            None => {
                ensure_ports(vm)?;
                vm.current_ports[0].clone()
            }
        }
    } else {
        arity(a, 1, usize::MAX)?;
        a[0].clone()
    };
    if matches!(
        name,
        "put-char" | "put-u8" | "put-string" | "put-bytevector" | "put-datum"
    ) {
        let p = port_ref(vm, &value)?;
        arity(
            a,
            2,
            if matches!(name, "put-string" | "put-bytevector") {
                4
            } else {
                2
            },
        )?;
        let textual = !matches!(name, "put-u8" | "put-bytevector");
        check(p, false, textual)?;
        let data = match name {
            "put-char" => return write_data(vm, &value, &[character(&a[1])? as u32], true),
            "put-u8" => return write_data(vm, &value, &[integer(vm, &a[1], 255)? as u32], false),
            "put-datum" => {
                let text = vm.render_for_port(&a[1], false)?;
                return write_text(vm, Some(value), &text);
            }
            "put-string" => match vm.heap.get(&a[1]) {
                Ok(Object::String(chars, _)) => {
                    let range = output_range(vm, chars.len(), &a[2..])?;
                    if p.custom.is_some() {
                        return custom_write(vm, &value, a[1].clone(), range);
                    }
                    output_units(vm, range.len(), chars[range].iter().copied().map(u32::from))?
                }
                _ => return Err(fail("Expected string")),
            },
            _ => match vm.heap.get(&a[1]) {
                Ok(Object::Bytevector(bytes, _)) => {
                    let range = output_range(vm, bytes.len(), &a[2..])?;
                    if p.custom.is_some() {
                        return custom_write(vm, &value, a[1].clone(), range);
                    }
                    output_units(vm, range.len(), bytes[range].iter().copied().map(u32::from))?
                }
                _ => return Err(fail("Expected bytevector")),
            },
        };
        return write_data(vm, &value, &data, textual);
    }
    if name == "%extract-output-port" {
        arity(a, 1, 1)?;
        let p = port_ref(vm, &value)?;
        if !p.output || p.standard {
            return Err(fail("Not an extractable output port"));
        }
        a[0] = vm.heap.extract_port_output(&value)?;
        return Ok(Action::Return(core::mem::take(a)));
    }
    let p = port_ref(vm, &value)?;
    match name {
        "get-line"
            if p.input
                && p.textual
                && p.host.is_none()
                && p.file.is_none()
                && p.backing.is_none()
                && p.custom.is_none() =>
        {
            check(p, true, true)?;
            arity(a, 1, 1)?;
            let start = p.position;
            return MemoryLine::read(vm, value, start);
        }
        "set-port-position!" => {
            arity(a, 2, 2)?;
            if p.custom.is_some() {
                check(p, p.input, p.textual)?;
                return crate::custom_ports::scheme(
                    vm,
                    "%custom-set-position",
                    return_bundle([value, a[1].clone()])?,
                );
            }
            if p.closed || p.standard || p.backing.is_some() {
                return Err(fail("Port has no settable position"));
            }
            use num_traits::{Signed, ToPrimitive};
            vm.charge_work(1)?;
            let position = vm.number_ref(&a[1])?.integer_ref()?;
            if position.is_negative() {
                return Err(fail("Port position must be nonnegative"));
            }
            match position.to_usize().filter(|pos| *pos <= p.data.len()) {
                Some(pos) => {
                    vm.heap.set_port_cursor(&value, pos, p.exhausted)?;
                    return Ok(return_port_result(a, Value::Unspecified));
                }
                None => {
                    return io_failure(
                        vm,
                        value,
                        "&i/o-invalid-position",
                        return_bundle([a[1].clone()])?,
                        false,
                    );
                }
            }
        }
        "flush-output-port" | "output-port-buffer-mode" => {
            arity(a, 1, 1)?;
            check(p, false, p.textual)?;
            if name == "flush-output-port" {
                let host_index = p.host.or_else(|| {
                    p.backing
                        .as_ref()
                        .and_then(|backing| port_ref(vm, backing).ok()?.host)
                });
                if let (Some(index), Some(host)) = (host_index, vm.host_io.clone()) {
                    if let Err(cause) = host.flush(if index == 2 {
                        crate::HostStream::Error
                    } else {
                        crate::HostStream::Output
                    }) {
                        return Err(vm.host_failure(value.clone(), false, cause));
                    }
                }
                if let Some(backing) = &p.backing {
                    if port_ref(vm, backing)?.custom.is_some() {
                        return Ok(Action::Apply(
                            Value::Primitive("flush-output-port"),
                            return_bundle([backing.clone()])?,
                        ));
                    }
                }
            }
            return ret(if name == "output-port-buffer-mode" {
                Value::symbol(p.buffer_mode.as_deref().unwrap_or("none"))?
            } else {
                Value::Unspecified
            });
        }
        "port-transcoder" => {
            arity(a, 1, 1)?;
            return ret(p.transcoder.clone().unwrap_or(Value::Boolean(false)));
        }
        "port-has-port-position?" | "port-has-set-port-position!?" => {
            arity(a, 1, 1)?;
            return ret(Value::Boolean(if let Some(handlers) = &p.custom {
                handlers[if name == "port-has-port-position?" {
                    2
                } else {
                    3
                }] != Value::Boolean(false)
            } else {
                !p.standard && p.backing.is_none()
            }));
        }
        "port-position" => {
            arity(a, 1, 1)?;
            if p.custom.is_some() {
                check(p, p.input, p.textual)?;
                if let Some(mark) = p.first_text_mark() {
                    let cookie = mark.cookie(&vm.heap)?;
                    return ret(vm.heap.alloc(Object::PortPosition {
                        owner: value,
                        cookie,
                        ahead: Vec::new(),
                        eof: false,
                    })?);
                }
                return crate::custom_ports::scheme(
                    vm,
                    "%custom-position",
                    return_bundle([value])?,
                );
            }
            if p.closed || p.standard || p.backing.is_some() {
                return Err(fail("Port has no position"));
            }
            let n = number(vm, p.position)?;
            return ret(n);
        }
        "port-eof?" | "get-char" | "lookahead-char" | "read-char" | "peek-char" | "get-u8"
        | "lookahead-u8" => {
            if !optional {
                arity(a, 1, 1)?;
            }
            return read_unit(vm, value, name);
        }
        _ => {}
    }
    let mut p = p.snapshot()?;
    match name {
        "close-port" | "close-input-port" | "close-output-port" => {
            arity(a, 1, 1)?;
            if name == "close-input-port" && !p.input || name == "close-output-port" && !p.output {
                return Err(fail("Wrong port direction"));
            }
            if p.closed {
                return ret(Value::Unspecified);
            }
            p.closed = true;
            if let Some(backing) = &p.backing {
                let backing = backing.clone();
                if port_ref(vm, &backing)?.custom.is_some() {
                    let args = crate::vm::return_bundle([backing])?;
                    store(vm, &value, p)?;
                    return Ok(Action::Apply(Value::Primitive("close-port"), args));
                }
            }
            if let Some(handlers) = &p.custom {
                let callback = handlers[4].clone();
                // Prepare the entire action before committing the closed flag.
                let action = if callback == Value::Boolean(false) {
                    ret(Value::Unspecified)?
                } else {
                    let args = crate::vm::return_bundle([value.clone(), callback])?;
                    crate::custom_ports::scheme(vm, "%custom-close", args)?
                };
                p.data.clear();
                p.position = 0;
                store(vm, &value, p)?;
                return Ok(action);
            }
            if p.output {
                let host_index = p.host.or_else(|| {
                    p.backing
                        .as_ref()
                        .and_then(|backing| port_ref(vm, backing).ok()?.host)
                });
                if let (Some(index), Some(host)) = (host_index, vm.host_io.clone()) {
                    store(vm, &value, p)?;
                    if let Err(cause) = host.flush(if index == 2 {
                        crate::HostStream::Error
                    } else {
                        crate::HostStream::Output
                    }) {
                        return Err(vm.host_failure(value, false, cause));
                    }
                    return ret(Value::Unspecified);
                }
            }
        }
        "get-datum" | "read" => {
            if !optional {
                arity(a, 1, 1)?;
            }
            check(&p, true, true)?;
            let streaming = p.host.is_some()
                || p.backing
                    .as_ref()
                    .map(|b| port_ref(vm, b).map(|raw| raw.host.is_some()))
                    .transpose()?
                    .unwrap_or(false);
            if callbacks(vm, &p)? || streaming {
                let action = crate::custom_ports::scheme(
                    vm,
                    "%port-datum",
                    return_bundle([value.clone()])?,
                )?;
                p.reader_line = 1;
                p.reader_column = 1;
                p.reader_byte = 0;
                p.reader_cr = false;
                store(vm, &value, p)?;
                return Ok(action);
            }
            fill(vm, &value, &mut p, usize::MAX)?;
            let scalars = p.data[p.position..]
                .iter()
                .copied()
                .take_while(|c| *c != crate::codecs::BAD)
                .map(|c| char::from_u32(c).expect("port scalar"));
            let (source, count) = crate::reader::port_text(scalars, &vm.cancellation)?;
            let available = p.position + count;
            let (datum, bytes) = crate::reader::read_port_one(
                &source,
                &vm.limits,
                vm.heap.budget.as_ref(),
                &vm.cancellation,
            );
            match datum {
                Ok(datum) => {
                    if datum.is_none() && available < p.data.len() {
                        p.position = available + 1;
                        store(vm, &value, p)?;
                        return io_failure(vm, value, "&i/o-decoding", vec![], false);
                    }
                    let v = match datum {
                        Some(d) => vm.import(&d, true, 0)?,
                        None => vm.eof.clone(),
                    };
                    if bytes == source.len() {
                        p.position = available;
                    } else {
                        for (index, _) in source[..bytes].chars().enumerate() {
                            crate::reader::check_reader_work(Some(&vm.cancellation), index)?;
                            p.position += 1;
                        }
                    }
                    store(vm, &value, p)?;
                    return ret(v);
                }
                Err(e) if e.kind == ErrorKind::Reader && available < p.data.len() => {
                    p.position = available + 1;
                    store(vm, &value, p)?;
                    return io_failure(vm, value, "&i/o-decoding", vec![], false);
                }
                Err(e) if matches!(e.kind, ErrorKind::Reader | ErrorKind::Restriction) => {
                    p.reader_line = 1;
                    p.reader_column = 1;
                    p.reader_byte = 0;
                    p.reader_cr = false;
                    for (index, c) in source[..bytes].chars().enumerate() {
                        crate::reader::check_reader_work(Some(&vm.cancellation), index)?;
                        account_reader_character(&mut p, c);
                        p.position += 1;
                    }
                    let (line, column) = (p.reader_line, p.reader_column);
                    store(vm, &value, p)?;
                    if e.kind == ErrorKind::Restriction {
                        return Err(e.with_span(crate::SourceSpan::synthetic_static(
                            "<input-port>",
                            bytes,
                            bytes,
                            line,
                            column,
                        )));
                    }
                    let message = reader_message("<input-port>", line, column, e.kind, &e.message)?;
                    return lexical_failure(vm, value, &message);
                }
                Err(e) => return Err(e),
            }
        }
        "get-string-n"
        | "get-string-all"
        | "get-line"
        | "get-bytevector-n"
        | "get-bytevector-all"
        | "get-bytevector-some"
        | "get-string-n!"
        | "get-bytevector-n!" => {
            let textual = name.starts_with("get-string") || name == "get-line";
            check(&p, true, textual)?;
            let into = name.ends_with('!');
            let mut all = name.ends_with("-all");
            let count = if into {
                arity(a, 4, 4)?;
                let len = match vm.heap.get(&a[1])? {
                    Object::String(s, true) if textual => s.len(),
                    Object::Bytevector(b, true) if !textual => b.len(),
                    _ => return Err(fail("Expected mutable input buffer")),
                };
                let start = integer(vm, &a[2], len)?;
                integer(vm, &a[3], len - start)?
            } else if name.ends_with("-n") {
                arity(a, 2, 2)?;
                match read_count(vm, &a[1])? {
                    Some(n) => n,
                    None => {
                        all = true;
                        LIMIT
                    }
                }
            } else {
                arity(a, 1, 1)?;
                if name == "get-bytevector-some" {
                    1
                } else if all {
                    LIMIT
                } else {
                    usize::MAX
                }
            };
            if callbacks(vm, &p)? {
                if name == "get-line" {
                    return crate::custom_ports::scheme(
                        vm,
                        "%custom-line",
                        return_bundle([value])?,
                    );
                }
                if all {
                    return crate::custom_ports::scheme(
                        vm,
                        "%custom-read-all",
                        return_bundle([value])?,
                    );
                }
                let n = number(vm, count)?;
                return if into {
                    crate::custom_ports::scheme(
                        vm,
                        "%custom-read-into",
                        return_bundle([value, a[1].clone(), a[2].clone(), n])?,
                    )
                } else {
                    crate::custom_ports::scheme(vm, "%custom-read", return_bundle([value, n])?)
                };
            }
            if name == "get-line" {
                return read_line(vm, value, p);
            }
            fill(vm, &value, &mut p, count)?;
            if count != 0 && p.position == p.data.len() {
                if p.exhausted {
                    p.exhausted = false;
                    store(vm, &value, p)?;
                }
                return Ok(return_port_result(a, vm.eof.clone()));
            }
            let end = p.position + count.min(p.data.len() - p.position);
            vm.charge((end - p.position) as u64)?;
            if let Some(i) = p.data[p.position..end]
                .iter()
                .position(|c| *c == crate::codecs::BAD)
            {
                p.position += i + 1;
                store(vm, &value, p)?;
                return io_failure(vm, value, "&i/o-decoding", vec![], false);
            }
            if into {
                let start = integer(vm, &a[2], usize::MAX)?;
                let units = &p.data[p.position..end];
                let result = number(vm, units.len())?;
                let range = start..start + units.len();
                // fill has already published any fetched input. Target kind,
                // mutability and range were checked before filling the port.
                vm.heap
                    .set_port_cursor(&value, end, p.exhausted && units.len() == count)?;
                if textual {
                    let target = &mut vm.heap.writable_chars(&a[1])?[range];
                    for (slot, &unit) in target.iter_mut().zip(units) {
                        *slot = char::from_u32(unit).expect("port scalar");
                    }
                } else {
                    let target = &mut vm.heap.writable_bytes(&a[1])?[range];
                    for (slot, &unit) in target.iter_mut().zip(units) {
                        *slot = unit as u8;
                    }
                }
                return Ok(return_port_result(a, result));
            }
            let result = result_data(vm, &p.data[p.position..end], textual)?;
            let consumed = end - p.position;
            p.position = end;
            if all && consumed == count {
                vm.heap.set_port_cursor(&value, p.position, p.exhausted)?;
                // 与JVM一致：先消费限额内结果，再前瞻；超限单元留给后续读取。
                fill(vm, &value, &mut p, 1)?;
                if let Some(next) = p.data.get(p.position).copied() {
                    if next == crate::codecs::BAD {
                        p.position += 1;
                        store(vm, &value, p)?;
                        return io_failure(vm, value, "&i/o-decoding", vec![], false);
                    }
                    return Err(Error::try_message(
                        ErrorKind::Restriction,
                        "Port read exceeds limit",
                    ));
                }
            }
            if consumed < count || all {
                p.exhausted = false;
            }
            store(vm, &value, p)?;
            return Ok(return_port_result(a, result));
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown port primitive",
            ));
        }
    }
    store(vm, &value, p)?;
    ret(Value::Unspecified)
}

#[cfg(test)]
mod output_slice_tests {
    use super::*;
    use crate::{ResourceLimits, resources::ResourceBudget};

    fn output(vm: &mut Vm, textual: bool) -> Value {
        vm.heap
            .alloc(Object::Port(Port::new(vec![0; 4], textual, false, true)))
            .unwrap()
    }

    #[test]
    fn buffer_mode_storage_publishes_once_and_rejects_non_symbols() {
        let mut vm = Vm::default();
        let value = output(&mut vm, false);
        for name in ["line", "block", "none"] {
            let before = port_ref(&vm, &value).unwrap().revision;
            call(
                &mut vm,
                "%file-buffer-mode!",
                vec![value.clone(), Value::symbol(name).unwrap()],
            )
            .unwrap();
            assert!(
                call(
                    &mut vm,
                    "%file-buffer-mode!",
                    vec![value.clone(), Value::Boolean(false)]
                )
                .is_err()
            );
            let current = port_ref(&vm, &value).unwrap();
            assert_eq!(current.buffer_mode.as_deref(), Some(name));
            assert_eq!(current.revision, before + 1);
        }
    }

    fn budget(vm: &mut Vm, bytes: u64) {
        vm.attach_budget(Some(
            ResourceBudget::new(ResourceLimits {
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
    }

    #[test]
    fn position_exhaustion_and_cancellation_preserve_cursor() {
        for pos in [2, 5] {
            for cancel in [false, true] {
                let mut vm = Vm::default();
                let value = output(&mut vm, true);
                let index = number(&mut vm, pos).unwrap();
                let expected = if cancel {
                    vm.cancellation.cancel();
                    ErrorKind::Cancelled
                } else {
                    let ledger = ResourceBudget::new(ResourceLimits {
                        work_units: 1,
                        ..Default::default()
                    })
                    .unwrap();
                    ledger.work(1).unwrap();
                    vm.attach_budget(Some(ledger));
                    ErrorKind::Resource
                };
                let outcome = call(&mut vm, "set-port-position!", vec![value.clone(), index]);
                assert!(matches!(outcome,Err(e) if e.kind==expected));
                let port = port_ref(&vm, &value).unwrap();
                assert_eq!((port.position, port.revision), (0, 0));
            }
        }
    }

    #[test]
    fn read_into_rejected_revision_preserves_destination_and_input() {
        for textual in [true, false] {
            let mut vm = Vm::default();
            let mut p = Port::new(vec![65, 90], textual, true, false);
            p.revision = u64::MAX;
            let port = vm.heap.alloc(Object::Port(p)).unwrap();
            let buffer = vm
                .heap
                .alloc(if textual {
                    Object::String(vec!['.'], true)
                } else {
                    Object::Bytevector(vec![0], true)
                })
                .unwrap();
            let zero = number(&mut vm, 0).unwrap();
            let one = number(&mut vm, 1).unwrap();
            let op = if textual {
                "get-string-n!"
            } else {
                "get-bytevector-n!"
            };
            let result = call(&mut vm, op, vec![port.clone(), buffer.clone(), zero, one]);
            assert!(matches!(result, Err(e) if e.kind == ErrorKind::Resource));
            let input = port_ref(&vm, &port).unwrap();
            assert_eq!((input.position, input.revision), (0, u64::MAX));
            match vm.heap.get(&buffer).unwrap() {
                Object::String(chars, true) => assert_eq!(chars, &['.']),
                Object::Bytevector(bytes, true) => assert_eq!(bytes, &[0]),
                _ => panic!("expected mutable buffer"),
            }
        }
    }

    #[test]
    fn decoder_and_raw_cursor_commit_under_one_heap_budget() {
        let mut vm = Vm::default();
        let raw = vm
            .heap
            .alloc(Object::Port(Port::new(
                vec![65, 66, 67],
                false,
                true,
                false,
            )))
            .unwrap();
        let tx = vm.native_transcoder.clone();
        let text = transcode(&mut vm, &raw, &tx).unwrap();
        let original = [
            port_ref(&vm, &raw).unwrap().revision,
            port_ref(&vm, &text).unwrap().revision,
        ];
        let mut pending = port(&vm, &text).unwrap();
        budget(&mut vm, 8);
        let failure = fill(&mut vm, &text, &mut pending, 3).unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert_eq!(port_ref(&vm, &raw).unwrap().position, 0);
        assert!(port_ref(&vm, &text).unwrap().data.is_empty());
        assert_eq!(
            [
                port_ref(&vm, &raw).unwrap().revision,
                port_ref(&vm, &text).unwrap().revision
            ],
            original
        );
        assert_eq!(vm.resources().allocation_bytes, 0);
        budget(&mut vm, 12);
        let mut retry = port(&vm, &text).unwrap();
        fill(&mut vm, &text, &mut retry, 3).unwrap();
        assert_eq!(port_ref(&vm, &raw).unwrap().position, 3);
        assert_eq!(port_ref(&vm, &text).unwrap().data, [65, 66, 67]);
        assert_eq!(vm.resources().allocation_bytes, 12);
    }

    #[test]
    fn utf16_memory_port_keeps_the_accepted_prefix_after_budget_failure() {
        for count in 0..4 {
            let mut vm = Vm::default();
            let raw = vm
                .heap
                .alloc(Object::Port(Port::new(Vec::new(), false, false, true)))
                .unwrap();
            let tx = vm
                .heap
                .alloc(Object::Transcoder(crate::codecs::Transcoder {
                    codec: vm.codecs[2].clone(),
                    kind: crate::codecs::Codec::Utf16,
                    eol: crate::codecs::Eol::None,
                    mode: crate::codecs::Mode::Raise,
                }))
                .unwrap();
            let p = transcode(&mut vm, &raw, &tx).unwrap();
            // A nonzero byte budget is required; each accepted output byte costs four.
            budget(&mut vm, (count * 4 + 1) as u64);
            let result = write_data(&mut vm, &p, &[65], true);
            assert!(matches!(result, Err(ref e) if e.kind == ErrorKind::Resource));
            let prefix = &[254, 255, 0, 65][..count];
            let saved = port_ref(&vm, &raw).unwrap();
            assert_eq!(saved.data, prefix);
            assert_eq!(saved.position, count);
            assert_eq!(vm.resources().allocation_bytes, (count * 4) as u64);
            budget(&mut vm, 8);
            write_data(&mut vm, &p, &[90], true).unwrap();
            let saved = port_ref(&vm, &raw).unwrap();
            assert_eq!(&saved.data[count..], &[0, 90]);
            assert_eq!(saved.position, count + 2);
        }
    }

    #[test]
    fn input_string_snapshot_charges_copy_before_port_and_preserves_source() {
        for length in [0usize, 1, 65] {
            let mut vm = Vm::default();
            let source = vm
                .heap
                .alloc(Object::String(vec!['🦀'; length], true))
                .unwrap();
            let copy = 16 + length as u64 * 4;
            let port = 160 + length as u64 * 4;
            let before = (vm.heap.live, vm.heap.bytes);
            for (limit, charged) in [(copy - 1, 0), (copy, copy), (copy + port - 1, copy)] {
                budget(&mut vm, limit);
                assert!(
                    matches!(call(&mut vm, "open-string-input-port", vec![source.clone()]), Err(e) if e.kind == ErrorKind::Resource)
                );
                assert_eq!(vm.resources().allocation_bytes, charged);
                assert_eq!((vm.heap.live, vm.heap.bytes), before);
            }
            budget(&mut vm, copy + port);
            let Action::Return(handles) =
                call(&mut vm, "open-string-input-port", vec![source.clone()]).unwrap()
            else {
                panic!("expected input port")
            };
            assert_eq!(vm.resources().allocation_bytes, copy + port);
            if length != 0 {
                vm.heap.set_string_character(&source, 0, 'z').unwrap();
            }
            assert_eq!(
                port_ref(&vm, &handles[0]).unwrap().data,
                vec!['🦀' as u32; length]
            );
        }
    }

    #[test]
    fn extracting_checks_allocation_before_resetting_the_port() {
        for textual in [false, true] {
            let mut vm = Vm::default();
            let value = vm
                .heap
                .alloc(Object::Port(Port::new(Vec::new(), textual, false, true)))
                .unwrap();
            write_data(&mut vm, &value, &[65, 90], textual).unwrap();
            let bytes = vm.heap.bytes;
            let revision = port_ref(&vm, &value).unwrap().revision;
            budget(&mut vm, 1);
            assert!(
                matches!(vm.heap.extract_port_output(&value), Err(ref e) if e.kind == ErrorKind::Resource)
            );
            let p = port_ref(&vm, &value).unwrap();
            assert_eq!(
                (&p.data[..], p.position, p.revision),
                (&[65, 90][..], 2, revision)
            );
            assert_eq!(vm.heap.bytes, bytes);
            budget(&mut vm, 256);
            let result = vm.heap.extract_port_output(&value).unwrap();
            match vm.heap.get(&result).unwrap() {
                Object::String(s, true) if textual => assert_eq!(s, &['A', 'Z']),
                Object::Bytevector(b, true) if !textual => assert_eq!(b, &[65, 90]),
                _ => panic!("incorrect extraction"),
            }
            let p = port_ref(&vm, &value).unwrap();
            assert_eq!((p.data.len(), p.position, p.revision), (0, 0, revision + 1));
        }
    }

    #[test]
    fn growing_port_records_capacity_and_logical_bytes_once() {
        let mut vm = Vm::default();
        let value = output(&mut vm, false);
        let old_capacity = port_ref(&vm, &value).unwrap().data.capacity();
        let old_heap = vm.heap.bytes;
        budget(&mut vm, 16);
        write_data(&mut vm, &value, &[1, 2, 3, 4, 5, 6, 7, 8], false).unwrap();
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!(p.data, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(
            vm.heap.bytes - old_heap,
            (p.data.capacity() - old_capacity) * 4
        );
        assert_eq!(vm.resources().allocation_bytes, 16);
        let copy = p.clone();
        store(&mut vm, &value, copy).unwrap();
        assert_eq!(vm.resources().allocation_bytes, 16);
    }

    #[test]
    fn memory_port_commits_the_allowed_prefix_before_size_error() {
        let mut vm = Vm::default();
        let mut p = Port::new(vec![11; LIMIT - 1], false, false, true);
        p.position = LIMIT - 1;
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        budget(&mut vm, 4);
        assert!(
            matches!(write_data(&mut vm,&value,&[12,13],false),Err(ref e) if e.kind==ErrorKind::Restriction)
        );
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!((p.position, p.revision, p.data.len()), (LIMIT, 1, LIMIT));
        assert_eq!(p.data[LIMIT - 2..], [11, 12]);
        assert_eq!(vm.resources().allocation_bytes, 4);
    }

    #[test]
    fn reserved_port_growth_charges_the_gap_and_keeps_the_allocation() {
        let mut vm = Vm::default();
        let mut p = Port::new(Vec::with_capacity(64), false, false, true);
        p.data.push(10);
        p.position = 3;
        let pointer = p.data.as_ptr();
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        budget(&mut vm, 12);
        write_data(&mut vm, &value, &[42], false).unwrap();
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!(p.data, [10, 0, 0, 42]);
        assert_eq!(p.data.as_ptr(), pointer);
        assert_eq!((p.position, p.revision), (4, 1));
        assert_eq!(vm.resources().allocation_bytes, 12);
        // Ordinary replacement must see the length already charged by the write.
        let copy = p.clone();
        store(&mut vm, &value, copy).unwrap();
        assert_eq!(vm.resources().allocation_bytes, 12);
    }

    #[test]
    fn rejected_reserved_growth_preserves_the_port_for_a_smaller_write() {
        let mut vm = Vm::default();
        let mut p = Port::new(Vec::with_capacity(8), false, false, true);
        p.data.push(11);
        p.position = 1;
        let pointer = p.data.as_ptr();
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        budget(&mut vm, 4);
        assert!(
            matches!(write_data(&mut vm, &value, &[12,13], false), Err(ref e) if e.kind == ErrorKind::Resource)
        );
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!((p.position, p.revision), (1, 0));
        assert_eq!(p.data, [11]);
        assert_eq!(vm.resources().allocation_bytes, 0);
        write_data(&mut vm, &value, &[12], false).unwrap();
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!(p.data.as_ptr(), pointer);
        assert_eq!(p.data, [11, 12]);
    }

    #[test]
    fn overwriting_existing_units_keeps_capacity_and_updates_aliases() {
        let mut vm = Vm::default();
        let mut initial = Port::new(Vec::with_capacity(128), true, false, true);
        initial.data.extend_from_slice(&[65, 66, 67]);
        initial.position = 1;
        let p = vm.heap.alloc(Object::Port(initial)).unwrap();
        let alias = p.clone();
        write_data(&mut vm, &p, &[0x1f600], true).unwrap();
        let stored = port_ref(&vm, &alias).unwrap();
        assert_eq!(stored.data.capacity(), 128);
        assert_eq!(stored.data, [65, 0x1f600, 67]);
        assert_eq!((stored.position, stored.revision), (2, 1));
    }

    #[test]
    fn overwriting_a_retired_revision_preserves_contents_and_position() {
        let mut vm = Vm::default();
        let mut initial = Port::new(vec![65, 66], false, false, true);
        initial.revision = u64::MAX;
        let p = vm.heap.alloc(Object::Port(initial)).unwrap();
        assert!(
            matches!(write_data(&mut vm,&p,&[7],false),Err(ref e) if e.kind == ErrorKind::Resource)
        );
        let stored = port_ref(&vm, &p).unwrap();
        assert_eq!(stored.data, [65, 66]);
        assert_eq!((stored.position, stored.revision), (0, u64::MAX));
    }

    #[test]
    fn one_scalar_slice_uses_only_four_workspace_bytes() {
        let mut vm = Vm::default();
        let dest = output(&mut vm, true);
        let mut chars = vec!['x'; 4096];
        chars[4095] = '😀';
        let text = vm.heap.alloc(Object::String(chars, true)).unwrap();
        let start = number(&mut vm, 4095).unwrap();
        let one = number(&mut vm, 1).unwrap();
        budget(&mut vm, 4);
        call(&mut vm, "put-string", vec![dest.clone(), text, start, one]).unwrap();
        assert_eq!(port(&vm, &dest).unwrap().data[0], '😀' as u32);
        assert_eq!(vm.resources().allocation_bytes, 4);
    }

    #[test]
    fn one_byte_slice_uses_only_four_workspace_bytes() {
        let mut vm = Vm::default();
        let dest = output(&mut vm, false);
        let bytes = vm
            .heap
            .alloc(Object::Bytevector(vec![255; 4096], true))
            .unwrap();
        let start = number(&mut vm, 4095).unwrap();
        budget(&mut vm, 4);
        call(&mut vm, "put-bytevector", vec![dest.clone(), bytes, start]).unwrap();
        assert_eq!(port(&vm, &dest).unwrap().data[0], 255);
        assert_eq!(vm.resources().allocation_bytes, 4);
    }

    #[test]
    fn insufficient_output_workspace_keeps_prior_port_contents() {
        let mut vm = Vm::default();
        let dest = output(&mut vm, true);
        budget(&mut vm, 7);
        let result = write_text(&mut vm, Some(dest.clone()), "文😀");
        assert!(matches!(result, Err(ref e) if e.kind == ErrorKind::Resource));
        let p = port(&vm, &dest).unwrap();
        assert_eq!((p.position, p.revision), (0, 0));
        assert_eq!(p.data, [0; 4]);
    }

    #[test]
    fn empty_or_invalid_slice_does_not_allocate_workspace() {
        let mut vm = Vm::default();
        let dest = output(&mut vm, true);
        let text = vm.heap.alloc(Object::String(vec!['雪'; 32], true)).unwrap();
        let end = number(&mut vm, 32).unwrap();
        let one = number(&mut vm, 1).unwrap();
        budget(&mut vm, 1);
        call(
            &mut vm,
            "put-string",
            vec![dest.clone(), text.clone(), end.clone()],
        )
        .unwrap();
        let rev = port(&vm, &dest).unwrap().revision;
        assert!(call(&mut vm, "put-string", vec![dest.clone(), text, end, one]).is_err());
        let p = port(&vm, &dest).unwrap();
        assert_eq!((p.position, p.revision), (0, rev));
        assert_eq!(vm.resources().allocation_bytes, 0);
    }
}

#[cfg(test)]
mod read_limit_tests {
    use super::*;

    #[test]
    fn output_growth_stays_bounded_and_preserves_partial_prefix() {
        let mut vm = Vm::default();
        let mut p = Port::new(vec![97; LIMIT - 1], true, false, true);
        p.position = LIMIT - 1;
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        let error = vm
            .heap
            .write_port_units(&value, &[120, 121], vm.limits.heap_bytes / 4)
            .unwrap_err();
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!(error.kind, ErrorKind::Restriction);
        assert_eq!(p.position, LIMIT);
        assert_eq!(p.data.len(), LIMIT);
        assert_eq!(p.data.capacity(), LIMIT);
        assert_eq!(p.data[LIMIT - 2..], [97, 120]);
    }

    #[test]
    fn output_growth_zero_fills_seek_gap_without_truncating_tail() {
        let mut vm = Vm::default();
        let mut p = Port::new(vec![11, 12], false, false, true);
        p.position = 5;
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        write_data(&mut vm, &value, &[42], false).unwrap();
        let mut p = port(&vm, &value).unwrap();
        assert_eq!(p.data, [11, 12, 0, 0, 0, 42]);
        p.position = 1;
        store(&mut vm, &value, p).unwrap();
        write_data(&mut vm, &value, &[19, 23], false).unwrap();
        let p = port_ref(&vm, &value).unwrap();
        assert_eq!(p.data, [11, 19, 23, 0, 0, 42]);
        assert_eq!(p.position, 3);
    }

    #[test]
    fn buffered_line_checks_eof_newline_and_decoding_before_capacity() {
        for tail in [
            vec![],
            vec![10, 122],
            vec![97, 122],
            vec![crate::codecs::BAD, 122],
        ] {
            let mut vm = Vm::default();
            let mut data = vec![97; LIMIT];
            data.extend_from_slice(&tail);
            let value = vm
                .heap
                .alloc(Object::Port(Port::new(data, true, true, false)))
                .unwrap();
            let result = call(&mut vm, "get-line", vec![value.clone()]);
            match tail.first().copied() {
                None | Some(10) => {
                    let Ok(Action::Return(values)) = result else {
                        panic!("boundary line must succeed");
                    };
                    assert!(
                        matches!(vm.heap.get(&values[0]), Ok(Object::String(chars, true)) if chars.len() == LIMIT)
                    );
                }
                Some(crate::codecs::BAD) => {
                    assert!(matches!(result, Ok(Action::RaiseCoded(_, ErrorKind::Io))));
                }
                _ => assert!(matches!(result, Err(error) if error.kind == ErrorKind::Restriction)),
            }
            assert_eq!(
                port(&vm, &value).unwrap().position,
                LIMIT + usize::from(!tail.is_empty())
            );
            assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn buffered_read_all_preserves_overflow_and_consumes_decoding_error() {
        for textual in [false, true] {
            for tail in [97, crate::codecs::BAD] {
                if !textual && tail == crate::codecs::BAD {
                    continue;
                }
                let mut vm = Vm::default();
                let mut data = vec![97; LIMIT];
                data.extend([tail, 122]);
                let value = vm
                    .heap
                    .alloc(Object::Port(Port::new(data, textual, true, false)))
                    .unwrap();
                let operation = if textual {
                    "get-string-all"
                } else {
                    "get-bytevector-all"
                };
                let result = call(&mut vm, operation, vec![value.clone()]);
                if tail == crate::codecs::BAD {
                    assert!(matches!(result, Ok(Action::RaiseCoded(_, ErrorKind::Io))));
                    assert_eq!(port(&vm, &value).unwrap().position, LIMIT + 1);
                } else {
                    assert!(matches!(result, Err(error) if error.kind == ErrorKind::Restriction));
                    assert_eq!(port(&vm, &value).unwrap().position, LIMIT);
                }
                assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
            }
        }
    }
}

#[cfg(test)]
mod memory_line_tests {
    use super::*;
    use crate::RunState;

    #[test]
    fn sliced_line_keeps_a_temporary_port_live_and_returns_a_mutable_result() {
        let mut vm = Vm::default();
        vm.start(
            r#"(let ((s (get-line (open-string-input-port
                     (string-append (make-string 4099 #\λ) "\nx")))))
                     (string-set! s 4098 #\z)
                     (list (string-length s) (char->integer (string-ref s 0)) (char->integer (string-ref s 4098))))"#,
        )
        .unwrap();
        let mut scans = 0;
        let mut copies = 0;
        let mut previous = 0;
        loop {
            if let Some(crate::native_work::PendingWork::MemoryLine(line)) = &vm.native_work {
                let progress = line.length + line.chars.len();
                // 一次步进可以完成最后一段查找并复制第一段字符。
                assert!(progress > previous && progress - previous <= 2 * MemoryLine::CHUNK);
                previous = progress;
                if line.next_position.is_some() {
                    copies += 1
                } else {
                    scans += 1
                }
                vm.try_collect_garbage().unwrap();
            }
            match vm.run_slice(1).unwrap() {
                RunState::Yielded => (),
                RunState::Complete(out) => {
                    assert_eq!(out.values, ["(4099 955 122)"]);
                    break;
                }
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected suspended line read"),
            }
        }
        assert!(scans >= 16 && copies >= 16);
    }

    #[test]
    fn cancel_during_line_copy_leaves_the_port_at_its_original_position() {
        let mut vm = Vm::default();
        vm.eval(r#"(define p (open-string-input-port (string-append "x" (make-string 4099 #\λ) "\nz")))"#).unwrap();
        vm.eval("(get-char p)").unwrap();
        vm.start("(get-line p)").unwrap();
        loop {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            if matches!(vm.native_work.as_ref(), Some(crate::native_work::PendingWork::MemoryLine(line)) if !line.chars.is_empty())
            {
                break;
            }
        }
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(list (port-position p) (string-length (get-line p)) (get-line p) (eof-object? (get-line p)))").unwrap().values,[r#"(1 4099 "z" #t)"#]);
    }
}

#[cfg(test)]
mod interaction_input_tests {
    use super::*;

    fn input_vm(text: &str) -> (Vm, Value) {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("0").unwrap();
        let p = vm
            .heap
            .alloc(Object::Port(Port::new(
                text.chars().map(u32::from).collect(),
                true,
                true,
                false,
            )))
            .unwrap();
        vm.current_ports[0] = p.clone();
        (vm, p)
    }
    fn partial(vm: &mut Vm, value: &Value, prefix: &str, position: usize) {
        let revision = commit_command_position(vm, value, position).unwrap();
        vm.interaction_input = Some(InteractionInput {
            port: value.clone(),
            prefix: prefix.into(),
            revision,
        });
    }

    #[test]
    fn another_reader_retires_the_old_command_prefix() {
        let (mut vm, p) = input_vm("abcd\nnext");
        partial(&mut vm, &p, "ab", 2);
        assert_eq!(
            vm.eval("(char->integer (get-char (current-input-port)))")
                .unwrap()
                .values,
            ["99"]
        );
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("d"));
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("next"));
        assert_eq!(vm.interaction_read_line().unwrap(), None);
    }

    #[test]
    fn pending_command_roots_survive_collection_and_port_switch_discards_prefix() {
        let (mut vm, p) = input_vm("abcd\n");
        partial(&mut vm, &p, "ab", 2);
        vm.current_ports[0] = vm.standard_ports[0].clone();
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&p).is_ok());
        let other = vm
            .heap
            .alloc(Object::Port(Port::new(
                "next\n".chars().map(u32::from).collect(),
                true,
                true,
                false,
            )))
            .unwrap();
        let zero = vm.num(Number::integer(0)).unwrap();
        crate::files::call(&mut vm, "%current-port-set!", vec![zero, other]).unwrap();
        assert!(vm.interaction_input.is_none());
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("next"));
        vm.try_collect_garbage().unwrap();
        assert!(vm.heap.get(&p).is_err());
    }

    #[test]
    fn host_read_failure_retries_prefix_but_replacement_starts_a_new_command() {
        use crate::{HostIo, HostIoResult, HostStream};
        use alloc::{boxed::Box, sync::Arc};
        use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        struct Input {
            bytes: &'static [u8],
            offset: AtomicUsize,
            fail: AtomicBool,
        }
        impl HostIo for Input {
            fn read(&self, out: &mut [u8]) -> HostIoResult<usize> {
                let offset = self.offset.load(Ordering::Relaxed);
                if offset == 2 && self.fail.swap(false, Ordering::Relaxed) {
                    return Err(Box::new(Error::try_message(
                        ErrorKind::Io,
                        "Temporary input error",
                    )));
                }
                let Some(byte) = self.bytes.get(offset) else {
                    return Ok(0);
                };
                out[0] = *byte;
                self.offset.store(offset + 1, Ordering::Relaxed);
                Ok(1)
            }
            fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
                Ok(())
            }
            fn flush(&self, _: HostStream) -> HostIoResult<()> {
                Ok(())
            }
        }
        for replace in [false, true] {
            let mut vm = Vm::default();
            vm.enable_interaction().unwrap();
            vm.eval("(define kept 42)").unwrap();
            let original = Arc::new(Input {
                bytes: b"abcd\n",
                offset: AtomicUsize::new(0),
                fail: AtomicBool::new(true),
            });
            vm.set_host_io(Some(original.clone())).unwrap();
            assert_eq!(vm.interaction_read_line().unwrap_err().kind, ErrorKind::Io);
            assert_eq!(original.offset.load(Ordering::Relaxed), 2);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
            if replace {
                vm.set_host_io(Some(Arc::new(Input {
                    bytes: b"new\n",
                    offset: AtomicUsize::new(0),
                    fail: AtomicBool::new(false),
                })))
                .unwrap();
            } else {
                vm.set_host_io(Some(original)).unwrap();
            }
            assert_eq!(
                vm.interaction_read_line().unwrap().as_deref(),
                Some(if replace { "new" } else { "abcd" })
            );
            assert_eq!(vm.interaction_read_line().unwrap(), None);
        }
    }

    #[test]
    fn empty_eof_utf8_limit_and_invalid_scalar_keep_command_boundaries() {
        let (mut vm, _) = input_vm("\n😀\nlast");
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some(""));
        vm.limits.source_bytes = 4;
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("😀"));
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("last"));
        assert_eq!(vm.interaction_read_line().unwrap(), None);
        let (mut vm, _) = input_vm("abcd\nnext");
        vm.limits.source_bytes = 2;
        assert_eq!(
            vm.interaction_read_line().unwrap_err().kind,
            ErrorKind::Resource
        );
        assert!(vm.interaction_input.is_none());
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("d"));
        let p = vm
            .heap
            .alloc(Object::Port(Port::new(
                vec![b'a' as u32, crate::codecs::BAD, b'b' as u32, 10],
                true,
                true,
                false,
            )))
            .unwrap();
        vm.current_ports[0] = p;
        assert_eq!(vm.interaction_read_line().unwrap_err().kind, ErrorKind::Io);
        assert!(vm.interaction_input.is_none());
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("b"));
    }
}

#[cfg(test)]
mod bookmark_tests {
    use super::*;
    #[test]
    fn port_objects_bookmark_trace_visits_each_cookie_in_pages() {
        let mut vm = Vm::default();
        let mut port = Port::new(Vec::new(), true, true, true);
        port.enable_duplex().unwrap();
        let mut expected = Vec::new();
        for i in 0..131 {
            let value = match i % 3 {
                0 => vm.heap.alloc(Object::String(vec!['x'], true)).unwrap(),
                1 => Value::Character('λ'),
                _ => Value::symbol("same").unwrap(),
            };
            port.save_bookmark(&mut vm.heap, &value).unwrap();
            expected.push(value);
        }
        let mut start = 0;
        let mut visited = Vec::new();
        loop {
            let before = visited.len();
            let next = port.trace_bookmarks(start, &mut visited);
            assert!((1..=32).contains(&(visited.len() - before)));
            let Some(offset) = next else { break };
            start = offset;
        }
        assert_eq!(visited.len(), expected.len());
        let value = vm.heap.alloc(Object::Port(port)).unwrap();
        let root = vm.roots.keep(value.clone()).unwrap();
        let snapshot = super::port(&vm, &value).unwrap();
        vm.try_collect_garbage().unwrap();
        for (i, expected) in expected.iter().enumerate() {
            let mark = snapshot.duplex.as_ref().unwrap().text_marks[i];
            assert_eq!(mark.root(), visited[i]);
            assert_eq!(mark.cookie(&vm.heap).unwrap(), *expected);
            if let Value::Object(_) = expected {
                assert!(vm.heap.get(expected).is_ok());
            }
        }
        drop(root);
    }
    #[test]
    fn port_objects_bookmark_snapshot_does_not_duplicate_cookie_owners() {
        let mut vm = Vm::default();
        let marker = triomphe::Arc::<str>::from("saved-cookie");
        let mut p = Port::new(Vec::new(), true, true, true);
        p.enable_duplex().unwrap();
        for _ in 0..4096 {
            p.save_bookmark(&mut vm.heap, &Value::Symbol(marker.clone().into()))
                .unwrap();
        }
        let before = triomphe::Arc::strong_count(&marker);
        let snapshot = p.snapshot().unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), before);
        let value = vm.heap.alloc(Object::Port(p)).unwrap();
        drop(snapshot);
        let root = vm.roots.keep(value).unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), before);
        drop(root);
        vm.try_collect_garbage().unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), 1);
    }
}

#[cfg(test)]
mod fixed_port_publication {
    use super::*;

    #[test]
    fn fixed_objects_port_reset_commits_both_port_tables_and_input_together() {
        let mut vm = Vm::default();
        reset(&mut vm).unwrap();
        for allowed in 0..9 {
            let textual = vm.current_ports.clone();
            let binary = vm.standard_ports.clone();
            vm.interaction_input = Some(InteractionInput {
                port: textual[0].clone(),
                prefix: "(+ 40".into(),
                revision: 7,
            });
            let old_limit = vm.heap.set_test_object_limit(vm.heap.live + allowed);
            assert_eq!(reset(&mut vm).unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(
                vm.current_ports, textual,
                "textual ports, allowed {allowed}"
            );
            assert_eq!(vm.standard_ports, binary, "binary ports, allowed {allowed}");
            let saved = vm.interaction_input.as_ref().expect("input prefix");
            assert_eq!(
                (saved.port.clone(), saved.prefix.as_str(), saved.revision),
                (textual[0].clone(), "(+ 40", 7)
            );
            vm.heap.set_test_object_limit(old_limit);
            vm.try_collect_garbage().unwrap();
            reset(&mut vm).unwrap();
            assert!(vm.interaction_input.is_none());
            assert_ne!(vm.current_ports, textual);
            assert_ne!(vm.standard_ports, binary);
        }
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }
}
