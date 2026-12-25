use crate::{Error, ErrorKind, Limits, Number, Result};
mod atom;
mod exact_decimal;
mod exact_rectangular;
mod inexact_decimal;
mod location_copy;
mod retirement;
mod sequence_hint;
use alloc::{borrow::Cow, boxed::Box, format, string::String, vec::Vec};
use core::{num::NonZeroUsize, task::Poll};
pub(crate) use location_copy::LocationCopy;

/// datum 的源位置树。缩写的合成关键字与其原始符号共享来源。
#[derive(Clone, Debug, PartialEq)]
pub struct LocatedDatum {
    pub value: Datum,
    pub span: crate::SourceSpan,
    pub children: Vec<LocatedDatum>,
}

/// 只进行词法和 datum 解析，不展开宏或执行表达式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputStatus {
    Empty,
    Incomplete,
    Complete,
}

/// 输入按 Unicode 标量计数；peek 不消费输入，take 恰好消费一个标量。
pub trait DatumInput {
    fn peek(&mut self, ahead: usize) -> Result<Option<char>>;
    fn take(&mut self) -> Result<Option<char>>;
}

#[derive(Clone, Copy)]
struct StreamPosition {
    byte: usize,
    line: usize,
    column: usize,
    cr_column: Option<usize>,
}
impl Default for StreamPosition {
    fn default() -> Self {
        Self {
            byte: 0,
            line: 1,
            column: 1,
            cr_column: None,
        }
    }
}
impl StreamPosition {
    fn advance(&mut self, c: char) -> Result<()> {
        let overflow =
            || Error::try_message(ErrorKind::Restriction, "Source position limit exceeded");
        let mut next = *self;
        next.byte = next.byte.checked_add(c.len_utf8()).ok_or_else(overflow)?;
        let paired = next.cr_column.take().is_some() && matches!(c, '\n' | '\u{85}');
        if c == '\r' {
            next.cr_column = Some(next.column.checked_add(1).ok_or_else(overflow)?);
            next.line = next.line.checked_add(1).ok_or_else(overflow)?;
            next.column = 1;
        } else if !paired && matches!(c, '\n' | '\u{85}' | '\u{2028}') {
            next.line = next.line.checked_add(1).ok_or_else(overflow)?;
            next.column = 1;
        } else if !paired {
            next.column = next.column.checked_add(1).ok_or_else(overflow)?;
        }
        *self = next;
        Ok(())
    }
    fn span(self, name: &crate::SourceName, end: usize, next: Option<char>) -> crate::SourceSpan {
        // CRLF/CRNEL 在第二个标量之后才切换物理行。
        let (line, column) = match (self.cr_column, next) {
            (Some(column), Some('\n' | '\u{85}')) => (self.line - 1, column),
            _ => (self.line, self.column),
        };
        crate::SourceSpan::synthetic_shared(name.clone(), self.byte, end, line, column)
    }
}
pub(crate) fn preflight_error(
    name: &str,
    accepted: impl Iterator<Item = char>,
    token: Option<&crate::Cancellation>,
    error: Error,
) -> Error {
    let mut position = StreamPosition::default();
    for (index, scalar) in accepted.enumerate() {
        if index % 256 == 0 {
            if let Some(cancelled) = token.and_then(|token| token.check().err()) {
                return cancelled.at_source_start(name);
            }
        }
        if let Err(overflow) = position.advance(scalar) {
            return overflow;
        }
    }
    error.at_source_position(name, position.byte, position.line, position.column)
}

pub(crate) fn check_source_limit(
    name: &str,
    text: &str,
    limit: usize,
    token: Option<&crate::Cancellation>,
) -> Result<()> {
    if text.len() <= limit {
        return Ok(());
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Err(preflight_error(
        name,
        text[..end].chars(),
        token,
        Error::try_message(ErrorKind::Restriction, "Source exceeds byte limit"),
    ))
}
/// 将一个端口缓冲区中的有效标量编码为 UTF-8，同时记录可提交的标量数。
pub(crate) fn port_text(
    chars: impl Iterator<Item = char> + Clone,
    cancellation: &crate::Cancellation,
) -> Result<(String, usize)> {
    let mut bytes = 0usize;
    let mut count = 0usize;
    for c in chars.clone() {
        check_reader_work(Some(cancellation), count)?;
        bytes = bytes
            .checked_add(c.len_utf8())
            .ok_or_else(|| Error::allocation_failed("Port reader text too large"))?;
        count += 1;
    }
    cancellation.check()?;
    let mut text = String::new();
    text.try_reserve_exact(bytes)
        .map_err(|_| Error::allocation_failed("Reader token text allocation failed"))?;
    for (index, c) in chars.enumerate() {
        check_reader_work(Some(cancellation), index)?;
        text.push(c);
    }
    Ok((text, count))
}

pub(crate) fn port_coordinates(
    consumed: &str,
    cancellation: &crate::Cancellation,
) -> Result<(usize, usize)> {
    let mut position = StreamPosition::default();
    for (index, c) in consumed.chars().enumerate() {
        check_reader_work(Some(cancellation), index)?;
        position.advance(c)?;
    }
    Ok((position.line, position.column))
}
struct StreamLocation<'a> {
    name: &'a crate::SourceName,
    origin: usize,
    position: StreamPosition,
}

struct StreamCursor {
    at: usize,
    origin: usize,
}

struct StreamRead {
    cursor: StreamCursor,
    phase: TextPhase,
    state: DatumState,
    budget: crate::resources::ResourceBudget,
}

/// 从按标量交付数据的宿主输入读取带来源位置的 Scheme datum。
pub struct StreamDatumReader<I> {
    pending: Option<Box<StreamRead>>,
    input: I,
    name: crate::SourceName,
    buffer: String,
    position: StreamPosition,
    nodes: usize,
    limits: Limits,
    cancellation: crate::Cancellation,
}
impl<I: DatumInput> StreamDatumReader<I> {
    pub fn new(
        name: impl Into<String>,
        input: I,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        Self::with_name(input, limits, cancellation, || {
            crate::SourceName::try_from_owned(name.into())
        })
    }

    /// 从借用的名称创建 Reader。名称正文或共享句柄分配失败时返回资源错误。
    pub fn from_borrowed_name(
        name: &str,
        input: I,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        Self::with_name(input, limits, cancellation, || {
            crate::SourceName::try_copy(name)
        })
    }

    fn with_name(
        input: I,
        limits: Limits,
        cancellation: crate::Cancellation,
        make_name: impl FnOnce() -> Option<crate::SourceName>,
    ) -> Result<Self> {
        cancellation.check()?;
        let name =
            make_name().ok_or_else(|| Error::allocation_failed("Cannot retain source name"))?;
        Ok(Self {
            input,
            name,
            pending: None,
            buffer: String::new(),
            position: StreamPosition::default(),
            nodes: 0,
            limits,
            cancellation,
        })
    }
    pub fn read_next(&mut self) -> Result<Option<LocatedDatum>> {
        if self.pending.is_some() {
            loop {
                if let Poll::Ready(form) = self.read_slice(NonZeroUsize::MAX)? {
                    return Ok(form);
                }
            }
        }
        let budget = crate::resources::ResourceBudget::new(self.limits.resources)?;
        let mut cursor = StreamCursor {
            at: 0,
            origin: self.position.byte,
        };
        let value = self.with_parser(&mut cursor, &budget, |parser| {
            parser.skip(0)?;
            let form = if parser.peek()?.is_none() {
                None
            } else {
                Some(parser.datum(0)?.into_located())
            };
            Ok(Poll::Ready(form))
        })?;
        let Poll::Ready(form) = value else {
            unreachable!("synchronous stream read")
        };
        Ok(form)
    }

    /// 每次推进至多 steps 个解析步骤。Pending 后可用本方法或 read_next 继续。
    /// 一个 datum 的跨片读取共用资源预算。标量输入回调在调用线程中执行。
    /// 宽列表和向量的搬移可暂停，搬移期间会同时保留新旧缓冲区。
    /// 步数约束解析循环，单次宿主输入回调、分配和释放的耗时由宿主决定。
    pub fn read_slice(&mut self, steps: NonZeroUsize) -> Result<Poll<Option<LocatedDatum>>> {
        use fallible_collections::FallibleBox;
        let mut run = match self.pending.take() {
            Some(run) => run,
            None => <Box<StreamRead> as FallibleBox<_>>::try_new(StreamRead {
                cursor: StreamCursor {
                    at: 0,
                    origin: self.position.byte,
                },
                phase: TextPhase::Between,
                state: DatumState::default(),
                budget: crate::resources::ResourceBudget::new(self.limits.resources)?,
            })
            .map_err(|_| Error::allocation_failed("Cannot retain stream reader state"))?,
        };
        let result = self.with_parser(&mut run.cursor, &run.budget, |parser| {
            if let Some(cancel) = parser.cancellation {
                cancel.check()?;
            }
            parser.next_slice(&mut run.phase, &mut run.state, &mut steps.get(), true)
        });
        if matches!(result, Ok(Poll::Pending)) {
            self.pending = Some(run);
        }
        result
    }

    fn with_parser(
        &mut self,
        cursor: &mut StreamCursor,
        budget: &crate::resources::ResourceBudget,
        read: impl FnOnce(&mut Reader<'_>) -> Result<Poll<Option<LocatedDatum>>>,
    ) -> Result<Poll<Option<LocatedDatum>>> {
        let mut parser = Reader {
            source: Cow::Owned(core::mem::take(&mut self.buffer)),
            at: cursor.at,
            nodes: self.nodes,
            limits: &self.limits,
            cancellation: Some(&self.cancellation),
            located: true,
            source_text: None,
            stream: Some(StreamLocation {
                name: &self.name,
                origin: cursor.origin,
                position: self.position,
            }),
            input: Some(&mut self.input),
            budget: Some(budget),
        };
        let parsed = read(&mut parser);
        let stream = parser.stream.as_ref().expect("stream position");
        self.position = stream.position;
        self.nodes = parser.nodes;
        cursor.origin = stream.origin;
        cursor.at = parser.at;
        let consumed = parser.at;
        let mut buffer = parser.source.into_owned();
        let cancelled = self.cancellation.check();
        if matches!(parsed, Ok(Poll::Pending)) && cancelled.is_ok() {
            self.buffer = buffer;
            return parsed;
        }
        buffer.drain(..consumed);
        // Reuse short lookahead buffers. Release large token storage when possible.
        if buffer.capacity() > 8192 && buffer.len() < buffer.capacity() / 4 {
            let mut tail = String::new();
            if tail.try_reserve_exact(buffer.len()).is_ok() {
                tail.push_str(&buffer);
                buffer = tail;
            }
        }
        self.buffer = buffer;
        let span = || {
            self.position
                .span(&self.name, self.position.byte, self.buffer.chars().next())
        };
        cancelled.map_err(|e| e.with_span(span()))?;
        parsed.map_err(|e: Error| {
            if e.span.is_some() || (e.diagnostic_allocation_failed && e.offset.is_some()) {
                e
            } else if e.diagnostic_allocation_failed {
                e.at(self.position.byte)
            } else {
                e.with_span(span())
            }
        })
    }
}

pub struct DatumReader {
    pending: Option<(TextPhase, DatumState)>,
    pub(crate) budget: Option<crate::resources::ResourceBudget>,
    standalone_budget: Option<crate::resources::ResourceBudget>,
    source: crate::SourceText,
    at: usize,
    nodes: usize,
    limits: Limits,
    cancellation: crate::Cancellation,
}
impl DatumReader {
    /// 为独立工具解析创建累计资源账本；同一 Reader 的连续读取共享该账本。
    pub fn with_resources(
        name: impl Into<String>,
        text: &str,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        cancellation.check()?;
        let name = name.into();
        let budget = crate::resources::ResourceBudget::new(limits.resources)?;
        budget.source(&name, text, &cancellation)?;
        let mut reader = Self::from_text(name, text, limits, cancellation)?;
        reader.budget = Some(budget);
        Ok(reader)
    }
    /// 接收宿主的 UTF-16 源码，错误位置使用 UTF-8 字节偏移和 Unicode 标量列。
    pub fn from_utf16(name: impl Into<String>, units: &[u16], limits: Limits) -> Result<Self> {
        Self::from_utf16_with_cancellation(name, units, limits, crate::Cancellation::try_new()?)
    }

    pub fn from_utf16_with_cancellation(
        name: impl Into<String>,
        units: &[u16],
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        let name = name.into();
        let text = crate::source::decode_source_utf16(
            &name,
            units,
            limits.source_bytes,
            Some(&cancellation),
        )?;
        let source = crate::SourceText::from_owned_text(name, text, &cancellation)?;
        Self::from_source(source, limits, cancellation).standalone()
    }

    pub fn from_utf8(name: impl Into<String>, bytes: &[u8], limits: Limits) -> Result<Self> {
        Self::from_utf8_with_cancellation(name, bytes, limits, crate::Cancellation::try_new()?)
    }
    pub fn from_utf8_with_cancellation(
        name: impl Into<String>,
        bytes: &[u8],
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        let source =
            crate::SourceText::from_utf8(name.into(), bytes, limits.source_bytes, &cancellation)?;
        Self::from_source(source, limits, cancellation).standalone()
    }
    pub fn new(name: impl Into<String>, text: &str, limits: Limits) -> Result<Self> {
        Self::with_cancellation(name, text, limits, crate::Cancellation::try_new()?)
    }
    pub fn with_cancellation(
        name: impl Into<String>,
        text: &str,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        Self::from_text(name, text, limits, cancellation)?.standalone()
    }

    fn standalone(mut self) -> Result<Self> {
        self.standalone_budget = Some(crate::resources::ResourceBudget::new(
            self.limits.resources,
        )?);
        Ok(self)
    }

    pub(crate) fn from_text(
        name: impl Into<String>,
        text: &str,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Result<Self> {
        let name = name.into();
        cancellation.check().map_err(|e| e.at_source_start(&name))?;
        check_source_limit(&name, text, limits.source_bytes, Some(&cancellation))?;
        Ok(Self::from_source(
            crate::SourceText::with_cancellation(name, text, &cancellation)?,
            limits,
            cancellation,
        ))
    }

    pub(crate) fn from_source(
        source: crate::SourceText,
        limits: Limits,
        cancellation: crate::Cancellation,
    ) -> Self {
        Self {
            source,
            pending: None,
            budget: None,
            standalone_budget: None,
            at: 0,
            nodes: 0,
            limits,
            cancellation,
        }
    }
    pub fn source(&self) -> &crate::SourceText {
        &self.source
    }
    pub fn read_next(&mut self) -> Result<Option<LocatedDatum>> {
        loop {
            if let Poll::Ready(item) = self.read_slice(NonZeroUsize::MAX)? {
                return Ok(item);
            }
        }
    }

    /// 最多执行指定次数的语法树解析循环。Pending 后可再次调用，也可用 read_next 读完。
    /// 空白、注释、标记扫描和容器位置值的复制均按步推进。四种进制的长整数字面量转换按步推进。分数、复数与含小数点或指数的转换及部分复制和释放仍可能同步。
    pub fn read_slice(&mut self, steps: NonZeroUsize) -> Result<Poll<Option<LocatedDatum>>> {
        self.begin_standalone_read()?;
        let result = self.read_with_budget(&mut steps.get(), false);
        if !matches!(result, Ok(Poll::Pending)) {
            self.finish_standalone_read();
        }
        result
    }

    fn begin_standalone_read(&mut self) -> Result<()> {
        if self.budget.is_none() && self.standalone_budget.is_none() {
            self.standalone_budget = Some(crate::resources::ResourceBudget::new(
                self.limits.resources,
            )?);
        }
        Ok(())
    }

    fn finish_standalone_read(&mut self) {
        if let Some(standalone) = &mut self.standalone_budget {
            standalone.reset_reader_usage();
        }
    }

    fn read_with_budget(
        &mut self,
        remaining: &mut usize,
        retain_on_error: bool,
    ) -> Result<Poll<Option<LocatedDatum>>> {
        if let Err(cancelled) = self.cancellation.check() {
            if !retain_on_error {
                self.pending = None;
            }
            return Err(cancelled);
        }
        let (mut phase, mut state) = self.pending.take().unwrap_or_default();
        let mut parser = Reader {
            source: Cow::Borrowed(self.source.text()),
            at: self.at,
            nodes: self.nodes,
            limits: &self.limits,
            cancellation: Some(&self.cancellation),
            located: true,
            source_text: Some(&self.source),
            stream: None,
            budget: self.budget.as_ref().or(self.standalone_budget.as_ref()),
            input: None,
        };
        let result = parser.next_slice(&mut phase, &mut state, remaining, false);
        self.at = parser.at;
        self.nodes = parser.nodes;
        if let Err(cancelled) = self.cancellation.check() {
            if retain_on_error {
                if let Ok(Poll::Ready(Some(form))) = result {
                    state.attachment = Some(ParsedDatum::from_located(form));
                }
                self.pending = Some((phase, state));
            }
            return Err(cancelled);
        }
        if matches!(result, Ok(Poll::Pending)) || retain_on_error && result.is_err() {
            self.pending = Some((phase, state));
        }
        result.map_err(|failure: Error| {
            if failure.diagnostic_allocation_failed {
                let offset = failure.offset.unwrap_or(self.at);
                failure.at(offset)
            } else if failure.span.is_some() {
                failure
            } else {
                let offset = failure.offset.unwrap_or(self.at);
                failure.with_span(self.source.span(offset, offset))
            }
        })
    }
    pub fn read_all(&mut self) -> Result<Vec<LocatedDatum>> {
        self.begin_standalone_read()?;
        let result = self.collect_remaining();
        self.finish_standalone_read();
        result
    }

    fn collect_remaining(&mut self) -> Result<Vec<LocatedDatum>> {
        let mut forms = Vec::new();
        // Periodically return to the reader's cancellation check inside a single large form.
        let steps = NonZeroUsize::new(64).unwrap();
        while self.read_forms(&mut forms, steps, false)?.is_pending() {}
        Ok(forms)
    }

    pub(crate) fn read_forms(
        &mut self,
        forms: &mut Vec<LocatedDatum>,
        steps: NonZeroUsize,
        retain_on_error: bool,
    ) -> Result<Poll<()>> {
        let mut remaining = steps.get();
        while remaining > 0 {
            match self.read_with_budget(&mut remaining, retain_on_error)? {
                Poll::Ready(Some(form)) => {
                    if forms.try_reserve(1).is_err() {
                        if retain_on_error {
                            self.pending = Some((
                                TextPhase::Datum,
                                DatumState {
                                    attachment: Some(ParsedDatum::from_located(form)),
                                    ..DatumState::default()
                                },
                            ));
                        }
                        return Err(Error::allocation_failed("Reader forms allocation failed"));
                    }
                    forms.push(form);
                }
                Poll::Ready(None) => return Ok(Poll::Ready(())),
                Poll::Pending => break,
            }
        }
        Ok(Poll::Pending)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Datum {
    Unspecified,
    Boolean(bool),
    Number(Number),
    Character(char),
    String(String),
    Symbol(String),
    List(Vec<Datum>, Option<Box<Datum>>),
    Vector(Vec<Datum>),
    Bytevector(Vec<u8>),
}

fn boxed_tail(value: Datum) -> Result<Box<Datum>> {
    <Box<Datum> as fallible_collections::FallibleBox<Datum>>::try_new(value)
        .map_err(|_| Error::allocation_failed("Reader dotted tail allocation failed"))
}

fn location_copy_error(_: alloc::collections::TryReserveError) -> Error {
    Error::allocation_failed("Reader location value allocation failed")
}

fn copied_text(text: &str) -> Result<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len())
        .map_err(location_copy_error)?;
    copy.push_str(text);
    Ok(copy)
}

pub(crate) fn check_reader_work(
    cancellation: Option<&crate::Cancellation>,
    consumed: usize,
) -> Result<()> {
    if let Some(token) = cancellation.filter(|_| consumed % 256 == 0) {
        token.check()?;
    }
    Ok(())
}

fn byte_digits(byte: u8, buffer: &mut [u8; 3]) -> &str {
    let mut index = buffer.len();
    let mut value = byte;
    loop {
        index -= 1;
        buffer[index] = b'0' + value % 10;
        value /= 10;
        if value == 0 {
            return core::str::from_utf8(&buffer[index..]).expect("ASCII decimal digits");
        }
    }
}

fn render_text(
    text: &str,
    emit: &mut impl FnMut(char) -> Result<()>,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<()> {
    for character in text.chars() {
        check()?;
        emit(character)?;
    }
    Ok(())
}

impl Datum {
    pub(crate) fn copy_for_location(
        &self,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<Self> {
        let mut cursor = LocationCopy::default();
        loop {
            let mut remaining = usize::MAX;
            if let Poll::Ready(value) = cursor.read(self, cancellation, None, &mut remaining)? {
                return Ok(value);
            }
        }
    }
    /// 此 datum 自己持有的额外存储。枚举本体由调用方的容器计算。
    pub(crate) fn payload_bytes(&self) -> usize {
        let mut datum = self;
        let mut bytes = 0usize;
        loop {
            let (items, tail) = match datum {
                Self::Vector(items) => (items, None),
                Self::List(items, tail) => (items, tail.as_deref()),
                Self::Number(number) => return bytes.saturating_add(number.bytes()),
                Self::String(text) | Self::Symbol(text) => {
                    return bytes.saturating_add(text.capacity());
                }
                Self::Bytevector(data) => return bytes.saturating_add(data.capacity()),
                Self::Unspecified | Self::Boolean(_) | Self::Character(_) => return bytes,
            };
            bytes = bytes.saturating_add(
                items
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Self>()),
            );
            for item in items {
                bytes = bytes.saturating_add(item.payload_bytes());
            }
            let Some(next) = tail else { return bytes };
            bytes = bytes.saturating_add(core::mem::size_of::<Self>());
            datum = next;
        }
    }

    pub fn symbol(name: impl Into<String>) -> Self {
        Self::Symbol(name.into())
    }
    pub fn list(values: Vec<Self>) -> Self {
        Self::List(values, None)
    }
    pub fn write(&self) -> String {
        self.render(false)
    }

    /// Writes one datum to a caller-owned character sink without creating the
    /// complete output string internally.
    pub fn write_to<F>(&self, emit: &mut F) -> Result<()>
    where
        F: FnMut(char) -> Result<()>,
    {
        self.render_to(false, emit, &mut || Ok(()))
    }

    pub fn display(&self) -> String {
        self.render(true)
    }
    pub(crate) fn render(&self, display: bool) -> String {
        let mut text = String::new();
        self.render_to(
            display,
            &mut |character| {
                text.push(character);
                Ok(())
            },
            &mut || Ok(()),
        )
        .expect("infallible datum renderer");
        text
    }
    pub(crate) fn render_to(
        &self,
        display: bool,
        emit: &mut impl FnMut(char) -> Result<()>,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<()> {
        check()?;
        match self {
            Self::Unspecified => render_text("#<unspecified>", emit, check)?,
            Self::Boolean(value) => render_text(if *value { "#t" } else { "#f" }, emit, check)?,
            Self::Number(value) => render_text(&value.write(), emit, check)?,
            Self::Character(value) => {
                if display {
                    emit(*value)?
                } else {
                    render_text(&format!("#\\x{:x}", *value as u32), emit, check)?
                }
            }
            Self::String(value) => {
                if display {
                    for character in value.chars() {
                        check()?;
                        emit(character)?;
                    }
                } else {
                    emit('"')?;
                    for character in value.chars() {
                        check()?;
                        match character {
                            '"' => render_text("\\\"", emit, check)?,
                            '\\' => render_text("\\\\", emit, check)?,
                            '\n' => render_text("\\n", emit, check)?,
                            '\r' => render_text("\\r", emit, check)?,
                            '\t' => render_text("\\t", emit, check)?,
                            c if c.is_control() || c == '\u{2028}' => {
                                render_text(&format!("\\x{:x};", c as u32), emit, check)?
                            }
                            c => emit(c)?,
                        }
                    }
                    emit('"')?;
                }
            }
            Self::Symbol(value) => {
                let mut buffer = [0; 9];
                for (offset, character) in value.char_indices() {
                    check()?;
                    let spelling = symbol_character(value, offset, character, &mut buffer);
                    for c in spelling.chars() {
                        emit(c)?;
                    }
                }
            }
            Self::List(values, tail) => {
                emit('(')?;
                let mut first = true;
                let mut elements = values.as_slice();
                let mut rest = tail.as_deref();
                loop {
                    for value in elements {
                        if !first {
                            emit(' ')?;
                        }
                        first = false;
                        value.render_to(display, emit, check)?;
                    }
                    if let Some(Self::List(next, next_tail)) = rest {
                        elements = next;
                        rest = next_tail.as_deref();
                    } else {
                        break;
                    }
                }
                if let Some(value) = rest {
                    render_text(" . ", emit, check)?;
                    value.render_to(display, emit, check)?;
                }
                emit(')')?;
            }
            Self::Vector(values) => {
                render_text("#(", emit, check)?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        emit(' ')?;
                    }
                    value.render_to(display, emit, check)?;
                }
                emit(')')?;
            }
            Self::Bytevector(values) => {
                render_text("#vu8(", emit, check)?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        emit(' ')?;
                    }
                    let mut digits = [0; 3];
                    render_text(byte_digits(*value, &mut digits), emit, check)?;
                }
                emit(')')?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HexScalar(Option<u32>);

impl HexScalar {
    pub(crate) fn push(&mut self, c: char) -> bool {
        let Some(digit) = c.to_digit(16) else {
            return false;
        };
        let value = self.0.unwrap_or(0) * 16 + digit;
        if value > char::MAX as u32 {
            return false;
        }
        self.0 = Some(value);
        true
    }

    pub(crate) fn finish(self) -> Option<char> {
        self.0.and_then(char::from_u32)
    }
}

pub(crate) fn initial(c: char) -> bool {
    if c as u32 >= 128 {
        return matches!(crate::unicode::category(c), 1..=6 | 10 | 11 | 17 | 19 | 22..=27);
    }
    c.is_ascii_alphabetic()
        || matches!(
            c,
            '!' | '$' | '%' | '&' | '*' | '/' | ':' | '<' | '=' | '>' | '?' | '~' | '_' | '^'
        )
}
pub(crate) fn subsequent(c: char) -> bool {
    initial(c)
        || c.is_ascii_digit()
        || matches!(crate::unicode::category(c), 7..=9)
        || matches!(c, '+' | '-' | '.' | '@')
}
pub(crate) fn symbol_literal(name: &str, offset: usize, c: char) -> bool {
    if offset == 0 {
        initial(c) || matches!(name, "+" | "-" | "...") || name.starts_with("->")
    } else {
        subsequent(c)
    }
}

// A scalar escape needs at most six hex digits, plus its prefix and terminator.
pub(crate) fn symbol_character<'a>(
    name: &str,
    offset: usize,
    c: char,
    buffer: &'a mut [u8; 9],
) -> &'a str {
    if symbol_literal(name, offset, c) {
        return c.encode_utf8(buffer);
    }
    let mut value = u32::from(c);
    let mut start = buffer.len() - 1;
    buffer[start] = b';';
    loop {
        start -= 1;
        buffer[start] = b"0123456789abcdef"[(value & 15) as usize];
        value >>= 4;
        if value == 0 {
            break;
        }
    }
    buffer[start - 2..start].copy_from_slice(b"\\x");
    core::str::from_utf8(&buffer[start - 2..]).expect("ASCII scalar escape")
}
fn delimiter(c: char) -> bool {
    crate::unicode::whitespace(c) || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | '#')
}
fn intraline(c: char) -> bool {
    c == '\t' || crate::unicode::category(c) == 12
}
fn line_ending(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}')
}

fn line_comment_ending(c: char) -> bool {
    line_ending(c) || c == '\u{2029}'
}

pub(crate) const MAX_IDENTIFIER_TOKEN: usize = 65_536;
pub(crate) const MAX_NUMERIC_TOKEN: usize = 1_048_576;

pub(crate) fn token_unit_limit(first: Option<char>, second: Option<char>) -> usize {
    let numeric = matches!(first, Some('0'..='9' | '#' | '.'))
        || matches!(first, Some('+' | '-')) && second != Some('>');
    if numeric {
        MAX_NUMERIC_TOKEN
    } else {
        MAX_IDENTIFIER_TOKEN
    }
}

pub fn read(source: &str, limits: &Limits) -> Result<Vec<Datum>> {
    read_controlled(source, limits, None)
}

/// Reads exactly one datum without allocating a result vector for the root form.
///
/// The input must contain one datum followed only by whitespace and comments.
/// Empty input and multiple datums return a reader error.
pub fn read_one(source: &str, limits: &Limits) -> Result<Datum> {
    check_source_limit("<string>", source, limits.source_bytes, None)?;
    let budget = crate::resources::ResourceBudget::new(limits.resources)?;
    let mut reader = Reader {
        source: Cow::Borrowed(source),
        at: 0,
        nodes: 0,
        limits,
        cancellation: None,
        located: false,
        source_text: None,
        stream: None,
        input: None,
        budget: Some(&budget),
    };
    reader.skip(0)?;
    if reader.peek()?.is_none() {
        return Err(Error::try_message(
            crate::ErrorKind::Reader,
            "expected exactly one Scheme datum",
        ));
    }
    let value = reader.datum(0)?.value;
    reader.skip(0)?;
    if reader.peek()?.is_some() {
        return Err(Error::try_message(
            crate::ErrorKind::Reader,
            "expected exactly one Scheme datum",
        ));
    }
    Ok(value)
}

pub fn read_with_cancellation(
    source: &str,
    limits: &Limits,
    cancellation: &crate::Cancellation,
) -> Result<Vec<Datum>> {
    read_controlled(source, limits, Some(cancellation))
}
pub(crate) fn read_controlled(
    source: &str,
    limits: &Limits,
    cancellation: Option<&crate::Cancellation>,
) -> Result<Vec<Datum>> {
    if let Some(token) = cancellation {
        token.check()?;
    }
    let result = (|| {
        check_source_limit("<string>", source, limits.source_bytes, cancellation)?;
        let budget = crate::resources::ResourceBudget::new(limits.resources)?;
        let mut reader = Reader {
            source: Cow::Borrowed(source),
            at: 0,
            nodes: 0,
            limits,
            cancellation,
            located: false,
            source_text: None,
            stream: None,
            input: None,
            budget: Some(&budget),
        };
        let mut result = Vec::new();
        reader.skip(0)?;
        while reader.peek()?.is_some() {
            push_form(&mut result, reader.datum(0)?.value)?;
            reader.skip(0)?;
        }
        Ok(result)
    })();
    if let Some(token) = cancellation {
        token.check()?;
    }
    result
}

/// 发生词法错误时也返回已消费的字节数，端口可从该位置继续读取。
pub(crate) fn read_port_one(
    source: &str,
    limits: &Limits,
    budget: Option<&crate::resources::ResourceBudget>,
    cancellation: &crate::Cancellation,
) -> (Result<Option<Datum>>, usize) {
    if let Err(cancelled) = cancellation.check() {
        return (Err(cancelled), 0);
    }
    if source.len() > limits.source_bytes {
        return (
            Err(Error::try_message(
                ErrorKind::Restriction,
                "Source exceeds byte limit",
            )),
            0,
        );
    }
    let mut reader = Reader {
        source: Cow::Borrowed(source),
        at: 0,
        nodes: 0,
        limits,
        cancellation: Some(cancellation),
        located: false,
        source_text: None,
        stream: None,
        input: None,
        budget,
    };
    let result = (|| {
        reader.skip(0)?;
        match reader.peek()? {
            None => Ok(None),
            Some(')' | ']') => {
                reader.take()?;
                Err(reader.error("Unexpected closing bracket"))
            }
            Some(_) => Ok(Some(reader.datum(0)?.value)),
        }
    })();
    (result, reader.at)
}

struct Reader<'a> {
    budget: Option<&'a crate::resources::ResourceBudget>,
    source: Cow<'a, str>,
    at: usize,
    nodes: usize,
    limits: &'a Limits,
    cancellation: Option<&'a crate::Cancellation>,
    located: bool,
    source_text: Option<&'a crate::SourceText>,
    stream: Option<StreamLocation<'a>>,
    input: Option<&'a mut dyn DatumInput>,
}
fn push_form<T>(forms: &mut Vec<T>, value: T) -> Result<()> {
    forms
        .try_reserve(1)
        .map_err(|_| Error::allocation_failed("Reader forms allocation failed"))?;
    forms.push(value);
    Ok(())
}

fn reserve_text(out: &mut String, bytes: usize) -> Result<()> {
    out.try_reserve(bytes)
        .map_err(|_| Error::allocation_failed("Reader text allocation failed"))
}

fn push_char(out: &mut String, c: char) -> Result<()> {
    reserve_text(out, c.len_utf8())?;
    out.push(c);
    Ok(())
}

enum Elements {
    List(Vec<Datum>),
    Vector(Vec<Datum>),
    Bytes { bytes: Vec<u8>, invalid: bool },
}
impl Elements {
    fn push(&mut self, value: &mut Datum) -> Result<()> {
        match self {
            Self::List(values) | Self::Vector(values) => {
                values
                    .try_reserve(1)
                    .map_err(|_| Error::allocation_failed("Reader sequence allocation failed"))?;
                values.push(core::mem::replace(value, Datum::Unspecified));
            }
            Self::Bytes { bytes, invalid } if !*invalid => {
                if let Datum::Number(n) = value {
                    if let Ok(octet) = n.as_index(255) {
                        bytes.try_reserve(1).map_err(|_| {
                            Error::allocation_failed("Reader bytevector allocation failed")
                        })?;
                        bytes.push(octet as u8);
                        return Ok(());
                    }
                }
                // Finish reading the literal so bracket and lexical errors retain precedence.
                *invalid = true;
            }
            Self::Bytes { .. } => {}
        }
        Ok(())
    }
}
enum Compound {
    Discard,
    Sequence {
        close: char,
        values: Elements,
        tail: Option<Box<Datum>>,
        dotted: u8,
    },
    Abbreviation(&'static str),
}
struct ReadFrame {
    start: usize,
    position: Option<StreamPosition>,
    head_end: usize,
    form: Compound,
    children: Vec<LocatedDatum>,
}

impl ReadFrame {
    // 引用和点对先取得所有必要的存储，成功后才转移源值的所有权。
    fn assemble(&mut self, value: &mut Datum, reader: &Reader<'_>) -> Result<()> {
        match &mut self.form {
            Compound::Discard => {}
            Compound::Sequence {
                values,
                tail,
                dotted,
                ..
            } => {
                if *dotted == 1 {
                    let mut slot = boxed_tail(Datum::Unspecified)?;
                    *slot = core::mem::replace(value, Datum::Unspecified);
                    *tail = Some(slot);
                    *dotted = 2;
                } else {
                    values.push(value)?;
                }
            }
            Compound::Abbreviation(name) => {
                let mut pair = Vec::new();
                pair.try_reserve_exact(2).map_err(location_copy_error)?;
                pair.push(Datum::Symbol(copied_text(name)?));
                if !self.children.is_empty() {
                    let keyword = LocatedDatum {
                        value: Datum::Symbol(copied_text(name)?),
                        span: reader.location_span(self.start, self.head_end, self.position),
                        children: Vec::new(),
                    };
                    self.children.insert(0, keyword);
                }
                pair.push(core::mem::replace(value, Datum::Unspecified));
                *value = Datum::list(pair);
            }
        }
        Ok(())
    }
}
#[derive(Default)]
enum TextPhase {
    #[default]
    Between,
    Comment,
    Datum,
}

#[derive(Default)]
enum Trivia {
    #[default]
    Between,
    Line,
    Block(usize),
}

enum StringPhase {
    Text,
    Escape,
    Hex(HexScalar),
    BeforeLine,
    AfterLine,
}

struct StringLiteral {
    text: String,
    phase: StringPhase,
}

enum Scalar {
    String(StringLiteral),
    Atom(atom::Atom),
    Character(atom::Character),
}

struct ScalarToken {
    start: usize,
    position: Option<StreamPosition>,
    value: Scalar,
}

#[derive(Default)]
struct DatumState {
    stream_moves: bool,
    sequence_hint: Option<sequence_hint::SequenceHint>,
    prefix_move: Option<Box<sequence_hint::PrefixMove>>,
    scalar: Option<ScalarToken>,
    trivia: Trivia,
    stack: Vec<ReadFrame>,
    discards: usize,
    resume_after_comment: bool,
    discarded: Option<Datum>,
    attachment: Option<ParsedDatum>,
    copy: LocationCopy,
}
impl DatumState {
    fn retire_comment(
        &mut self,
        remaining: &mut usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<bool> {
        let Some(value) = &mut self.discarded else {
            return Ok(true);
        };
        while *remaining > 0 {
            if let Some(token) = cancellation {
                token.check()?;
            }
            let chunk = (*remaining).min(256);
            let mut available = chunk;
            let empty = retirement::contents(value, &mut available);
            *remaining -= chunk - available;
            if empty && available > 0 {
                self.discarded = None;
                *remaining -= 1;
                return Ok(true);
            }
        }
        Ok(false)
    }
}
struct ParsedDatum {
    value: Datum,
    location: Option<(crate::SourceSpan, Vec<LocatedDatum>)>,
}
impl ParsedDatum {
    fn from_located(form: LocatedDatum) -> Self {
        Self {
            value: form.value,
            location: Some((form.span, form.children)),
        }
    }
    fn into_located(self) -> LocatedDatum {
        let (span, children) = self.location.expect("Reader requested source locations");
        LocatedDatum {
            value: self.value,
            span,
            children,
        }
    }
}
impl Reader<'_> {
    fn ensure(&mut self, count: usize) -> Result<()> {
        if let Some(token) = self.cancellation {
            if token.is_cancelled() {
                token.check()?;
            }
        }
        let Some(input) = &mut self.input else {
            return Ok(());
        };
        let mut buffered = self.source[self.at..].chars().count();
        while buffered < count {
            let next = input.peek(buffered)?;
            if let Some(token) = self.cancellation {
                token.check()?;
            }
            let Some(c) = next else {
                break;
            };
            let origin = self.stream.as_ref().map_or(0, |stream| stream.origin);
            let length = origin
                .checked_add(self.source.len())
                .and_then(|n| n.checked_add(c.len_utf8()));
            if length.is_none_or(|n| n > self.limits.source_bytes) {
                let error = Error::try_message(ErrorKind::Restriction, "Source exceeds byte limit");
                if let Some(stream) = &self.stream {
                    let mut position = stream.position;
                    for scalar in self.source[self.at..].chars() {
                        position.advance(scalar)?;
                    }
                    return Err(error.with_span(position.span(stream.name, position.byte, None)));
                }
                return Err(error);
            }
            let buffer = self.source.to_mut();
            buffer
                .try_reserve(c.len_utf8())
                .map_err(|_| Error::allocation_failed("Reader stream buffer allocation failed"))?;
            buffer.push(c);
            buffered += 1;
        }
        Ok(())
    }
    fn peek(&mut self) -> Result<Option<char>> {
        self.ensure(1)?;
        Ok(self.source[self.at..].chars().next())
    }
    fn take(&mut self) -> Result<Option<char>> {
        let Some(c) = self.peek()? else {
            return Ok(None);
        };
        let mut position = self.stream.as_ref().map(|stream| stream.position);
        if let Some(next) = &mut position {
            next.advance(c)?;
        }
        if let Some(input) = &mut self.input {
            if input.take()? != Some(c) {
                return Err(Error::try_message(
                    ErrorKind::Reader,
                    "Input changed between peek and take",
                ));
            }
        }
        self.at += c.len_utf8();
        if let (Some(stream), Some(position)) = (&mut self.stream, position) {
            stream.position = position;
        }
        Ok(Some(c))
    }
    fn starts(&mut self, s: &str) -> Result<bool> {
        if self.input.is_none() {
            return Ok(self.source[self.at..].starts_with(s));
        }
        for (count, (byte, scalar)) in s.char_indices().enumerate() {
            self.ensure(count + 1)?;
            if !self.source[self.at + byte..].starts_with(scalar) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn after(&mut self, ascii_bytes: usize) -> Result<Option<char>> {
        self.ensure(ascii_bytes + 1)?;
        Ok(self
            .source
            .get(self.at + ascii_bytes..)
            .and_then(|text| text.chars().next()))
    }
    fn advance(&mut self, bytes: usize) -> Result<()> {
        let end = self.at + bytes;
        while self.at < end && self.take()?.is_some() {}
        Ok(())
    }
    fn error(&self, message: &str) -> Error {
        Error::try_message(ErrorKind::Reader, message).at(self.at)
    }
    fn incomplete(&self, message: &str) -> Error {
        let mut error = self.error(message);
        error.incomplete = true;
        error
    }
    fn depth(&self, depth: usize) -> Result<()> {
        if depth > self.limits.syntax_depth {
            Err(
                Error::try_message(ErrorKind::Restriction, "Datum nesting limit exceeded")
                    .at(self.at),
            )
        } else {
            Ok(())
        }
    }
    fn compact_skipped_stream(&mut self, depth: usize) {
        if depth == 0 && self.at >= 4096 {
            if let Some(stream) = &mut self.stream {
                self.source.to_mut().drain(..self.at);
                stream.origin += self.at;
                self.at = 0;
            }
        }
    }
    fn location_span(
        &self,
        start: usize,
        end: usize,
        position: Option<StreamPosition>,
    ) -> crate::SourceSpan {
        if let Some(source) = self.source_text {
            source.span(start, end)
        } else {
            let stream = self.stream.as_ref().unwrap();
            position.unwrap().span(
                stream.name,
                stream.origin + end,
                self.source[start..].chars().next(),
            )
        }
    }
    fn skip(&mut self, depth: usize) -> Result<()> {
        while self.skip_to_datum_or_comment(depth)? {
            let located = core::mem::replace(&mut self.located, false);
            let discarded = self.datum(depth + 1);
            self.located = located;
            discarded?;
            self.compact_skipped_stream(depth);
        }
        Ok(())
    }
    // A consumed #; leaves its datum to the caller's parser.
    fn skip_to_datum_or_comment(&mut self, depth: usize) -> Result<bool> {
        let mut trivia = Trivia::Between;
        loop {
            if let Poll::Ready(discard) = self.skip_slice(depth, &mut trivia)? {
                return Ok(discard);
            }
        }
    }

    fn skip_slice(&mut self, depth: usize, trivia: &mut Trivia) -> Result<Poll<bool>> {
        self.depth(depth)?;
        for _ in 0..256 {
            match trivia {
                Trivia::Line => {
                    if self.take()?.is_none_or(line_comment_ending) {
                        *trivia = Trivia::Between;
                    }
                }
                Trivia::Block(nesting) => {
                    if self.starts("#|")? {
                        self.depth(*nesting + 1)?;
                        self.advance(2)?;
                        *nesting += 1;
                    } else if self.starts("|#")? {
                        self.advance(2)?;
                        *nesting -= 1;
                        if *nesting == 0 {
                            *trivia = Trivia::Between;
                        }
                    } else if self.take()?.is_none() {
                        return Err(self.incomplete("Unclosed block comment"));
                    }
                }
                Trivia::Between => {
                    if self.peek()?.is_some_and(crate::unicode::whitespace) {
                        self.take()?;
                    } else if self.starts(";")? {
                        self.take()?;
                        *trivia = Trivia::Line;
                    } else if self.starts("#|")? {
                        self.advance(2)?;
                        *trivia = Trivia::Block(1);
                    } else if self.starts("#;")? {
                        self.advance(2)?;
                        return Ok(Poll::Ready(true));
                    } else if self.starts("#!r6rs")? {
                        self.advance(6)?;
                    } else {
                        return Ok(Poll::Ready(false));
                    }
                }
            }
            self.compact_skipped_stream(depth);
        }
        Ok(Poll::Pending)
    }
    fn next_slice(
        &mut self,
        phase: &mut TextPhase,
        state: &mut DatumState,
        remaining: &mut usize,
        stream_moves: bool,
    ) -> Result<Poll<Option<LocatedDatum>>> {
        loop {
            if *remaining == 0 {
                return Ok(Poll::Pending);
            }
            if matches!(phase, TextPhase::Between) {
                if !state.retire_comment(remaining, self.cancellation)? || *remaining == 0 {
                    return Ok(Poll::Pending);
                }
                *phase = match self.skip_slice(0, &mut state.trivia)? {
                    Poll::Pending => {
                        *remaining -= 1;
                        continue;
                    }
                    Poll::Ready(true) => TextPhase::Comment,
                    Poll::Ready(false) if self.peek()?.is_some() => TextPhase::Datum,
                    Poll::Ready(false) => return Ok(Poll::Ready(None)),
                };
            }
            let discarded = matches!(phase, TextPhase::Comment);
            self.located = !discarded;
            state.stream_moves = stream_moves;
            match self.datum_slice(usize::from(discarded), state, remaining)? {
                Poll::Pending => return Ok(Poll::Pending),
                Poll::Ready(item) if discarded => {
                    self.compact_skipped_stream(0);
                    *phase = TextPhase::Between;
                    *state = DatumState {
                        discarded: Some(item.value),
                        ..DatumState::default()
                    };
                }
                Poll::Ready(item) => return Ok(Poll::Ready(Some(item.into_located()))),
            }
        }
    }
    fn datum(&mut self, depth: usize) -> Result<ParsedDatum> {
        let mut state = DatumState::default();
        loop {
            let mut remaining = usize::MAX;
            if let Poll::Ready(item) = self.datum_slice(depth, &mut state, &mut remaining)? {
                return Ok(item);
            }
        }
    }
    fn datum_slice(
        &mut self,
        depth: usize,
        state: &mut DatumState,
        remaining: &mut usize,
    ) -> Result<Poll<ParsedDatum>> {
        loop {
            if *remaining == 0 {
                return Ok(Poll::Pending);
            }
            if state.prefix_move.is_some() {
                if let Some(cancel) = self.cancellation {
                    cancel.check()?;
                }
                sequence_hint::PrefixMove::advance(
                    &mut state.prefix_move,
                    state.stack.last_mut().expect("sequence frame"),
                    remaining,
                );
                continue;
            }
            if state.discarded.is_some() {
                if !state.retire_comment(remaining, self.cancellation)? {
                    return Ok(Poll::Pending);
                }
                continue;
            }
            if state.scalar.is_some() {
                *remaining -= 1;
                if let Some(done) = self.scalar_datum(state, remaining)? {
                    return Ok(Poll::Ready(done));
                }
                continue;
            }
            if let Some(item) = state.attachment.take() {
                if let Some(done) = self.attach_datum(state, item, remaining)? {
                    return Ok(Poll::Ready(done));
                }
                continue;
            }
            let DatumState {
                stack,
                discards,
                resume_after_comment,
                trivia,
                ..
            } = state;
            *remaining -= 1;
            self.depth(depth + stack.len())?;
            if let Some(budget) = self.budget.filter(|_| !*resume_after_comment) {
                budget.work(1)?;
                budget.allocate(core::mem::size_of::<LocatedDatum>() as u64)?;
            }
            *resume_after_comment = false;
            let Poll::Ready(discard) = self.skip_slice(depth + stack.len(), trivia)? else {
                *resume_after_comment = true;
                continue;
            };
            if discard {
                stack.try_reserve(1).map_err(|_| {
                    Error::allocation_failed("Reader comment stack allocation failed")
                })?;
                stack.push(ReadFrame {
                    start: self.at,
                    head_end: self.at,
                    position: None,
                    form: Compound::Discard,
                    children: Vec::new(),
                });
                *discards += 1;
                continue;
            }
            let start = self.at;
            let position = self.stream.as_ref().map(|stream| stream.position);
            let c = self.peek()?.ok_or_else(|| {
                let message = match stack.last().map(|frame| &frame.form) {
                    Some(Compound::Sequence { dotted: 0, .. }) => "Unclosed list",
                    Some(Compound::Sequence { dotted: 2, .. }) => {
                        "Expected closing bracket after dotted tail"
                    }
                    _ => "Expected datum",
                };
                self.incomplete(message)
            })?;
            let (start, position, value, children) = if matches!(c, ')' | ']') {
                if stack.is_empty() {
                    return Err(self.error("Unexpected closing bracket"));
                }
                let Some(Compound::Sequence {
                    close,
                    dotted: dotted @ (0 | 2),
                    ..
                }) = stack.last().map(|frame| &frame.form)
                else {
                    self.take()?;
                    return Err(self.error("Unexpected closing bracket"));
                };
                if c != *close {
                    if *dotted == 2 {
                        return Err(self.error("Expected closing bracket after dotted tail"));
                    }
                    return Err(self.error("Mismatched brackets"));
                }
                self.take()?;
                let frame = stack.pop().unwrap();
                let Compound::Sequence { values, tail, .. } = frame.form else {
                    unreachable!()
                };
                let value = match values {
                    Elements::List(items) => Datum::List(items, tail),
                    Elements::Vector(items) => Datum::Vector(items),
                    Elements::Bytes {
                        bytes,
                        invalid: false,
                    } => Datum::Bytevector(bytes),
                    Elements::Bytes { invalid: true, .. } => {
                        return Err(self.error("Bytevector literal requires exact octets"));
                    }
                };
                (frame.start, frame.position, value, frame.children)
            } else {
                if let Some(ReadFrame {
                    form: Compound::Sequence { values, dotted, .. },
                    ..
                }) = stack.last_mut()
                {
                    if *dotted == 2 {
                        return Err(self.error("Expected closing bracket after dotted tail"));
                    }
                    if *dotted == 0 && c == '.' && self.after(1)?.is_none_or(delimiter) {
                        let Elements::List(items) = values else {
                            return Err(self.error("Dot is not allowed in a vector or bytevector"));
                        };
                        if items.is_empty() {
                            self.take()?;
                            return Err(self.error("Dot requires preceding element"));
                        }
                        *dotted = 1;
                        self.take()?;
                        continue;
                    }
                }
                if self.nodes >= self.limits.syntax_nodes {
                    return Err(Error::try_message(
                        ErrorKind::Resource,
                        "Syntax node limit exceeded",
                    ));
                }
                let sequence = match c {
                    '(' => Some((')', Elements::List(Vec::new()), 1)),
                    '[' => Some((']', Elements::List(Vec::new()), 1)),
                    '#' if self.starts("#(")? => Some((')', Elements::Vector(Vec::new()), 2)),
                    '#' if self.starts("#vu8(")? => Some((
                        ')',
                        Elements::Bytes {
                            bytes: Vec::new(),
                            invalid: false,
                        },
                        5,
                    )),
                    _ => None,
                };
                let mark = if c == '#' && sequence.is_none() {
                    self.after(1)?
                } else {
                    Some(c)
                };
                let abbreviation = mark.filter(|c| matches!(c, '\'' | '`' | ','));
                if sequence.is_some() || abbreviation.is_some() {
                    // A rejected frame leaves both the opening token and its node allowance available.
                    stack.try_reserve(1).map_err(|_| {
                        Error::allocation_failed("Reader frame stack allocation failed")
                    })?;
                }
                self.nodes += 1;
                if let Some((close, values, length)) = sequence {
                    self.advance(length)?;
                    stack.push(ReadFrame {
                        start,
                        position,
                        head_end: self.at,
                        form: Compound::Sequence {
                            close,
                            values,
                            tail: None,
                            dotted: 0,
                        },
                        children: Vec::new(),
                    });
                    continue;
                }
                if let Some(mark) = abbreviation {
                    let syntax = c == '#';
                    self.advance(if syntax { 2 } else { 1 })?;
                    let splice = mark == ',' && self.starts("@")?;
                    if splice {
                        self.advance(1)?;
                    }
                    let name = match (syntax, mark, splice) {
                        (false, '\'', _) => "quote",
                        (false, '`', _) => "quasiquote",
                        (false, _, false) => "unquote",
                        (false, _, true) => "unquote-splicing",
                        (true, '\'', _) => "syntax",
                        (true, '`', _) => "quasisyntax",
                        (true, _, false) => "unsyntax",
                        (true, _, true) => "unsyntax-splicing",
                    };
                    stack.push(ReadFrame {
                        start,
                        position,
                        head_end: self.at,
                        form: Compound::Abbreviation(name),
                        children: Vec::new(),
                    });
                    continue;
                }
                let scalar = match c {
                    '"' => {
                        self.take()?;
                        Scalar::String(StringLiteral {
                            text: String::new(),
                            phase: StringPhase::Text,
                        })
                    }
                    '#' if self.starts("#\\")? => {
                        self.advance(2)?;
                        let first = self
                            .take()?
                            .ok_or_else(|| self.incomplete("Expected character"))?;
                        Scalar::Character(atom::Character::new(first))
                    }
                    _ => Scalar::Atom(atom::Atom::default()),
                };
                state.scalar = Some(ScalarToken {
                    start,
                    position,
                    value: scalar,
                });
                if let Some(done) = self.scalar_datum(state, remaining)? {
                    return Ok(Poll::Ready(done));
                }
                continue;
            };
            let location = (self.located && *discards == 0)
                .then(|| (self.location_span(start, self.at, position), children));
            if let Some(done) =
                self.attach_datum(state, ParsedDatum { value, location }, remaining)?
            {
                return Ok(Poll::Ready(done));
            }
        }
    }

    fn attach_datum(
        &self,
        state: &mut DatumState,
        item: ParsedDatum,
        remaining: &mut usize,
    ) -> Result<Option<ParsedDatum>> {
        let ParsedDatum {
            mut value,
            mut location,
        } = item;
        let DatumState {
            stack,
            discards,
            resume_after_comment,
            attachment,
            copy,
            ..
        } = state;
        loop {
            let Some(frame) = stack.last_mut() else {
                return Ok(Some(ParsedDatum { value, location }));
            };
            if state.stream_moves {
                if let Some(transfer) = sequence_hint::PrefixMove::for_stream_element(self, frame) {
                    state.prefix_move = Some(transfer);
                    *attachment = Some(ParsedDatum { value, location });
                    return Ok(None);
                }
            }
            if let Some((span, children)) = location.take() {
                let reserve = if matches!(frame.form, Compound::Abbreviation(_)) {
                    frame.children.try_reserve_exact(2)
                } else {
                    frame.children.try_reserve(1)
                };
                let copied = if reserve.is_err() {
                    Err(Error::allocation_failed(
                        "Reader child locations allocation failed",
                    ))
                } else {
                    copy.read(&value, self.cancellation, self.budget, remaining)
                };
                match copied {
                    Ok(Poll::Ready(value)) => frame.children.push(LocatedDatum {
                        value,
                        span,
                        children,
                    }),
                    incomplete => {
                        *attachment = Some(ParsedDatum {
                            value,
                            location: Some((span, children)),
                        });
                        return incomplete.map(|_| None);
                    }
                }
            }
            if let Err(error) = frame.assemble(&mut value, self) {
                *attachment = Some(ParsedDatum { value, location });
                return Err(error);
            }
            match &mut frame.form {
                Compound::Discard => {
                    stack.pop();
                    *discards -= 1;
                    state.discarded = Some(value);
                    // Continue the datum whose work was charged before its comment.
                    *resume_after_comment = true;
                    return Ok(None);
                }
                Compound::Sequence { .. } => {
                    sequence_hint::SequenceHint::on_element(
                        &mut state.sequence_hint,
                        &mut state.prefix_move,
                        self,
                        frame,
                    );
                    return Ok(None);
                }
                Compound::Abbreviation(_) => {
                    let frame = stack.pop().unwrap();
                    location = (!frame.children.is_empty()).then(|| {
                        (
                            self.location_span(frame.start, self.at, frame.position),
                            frame.children,
                        )
                    });
                    if *remaining == 0 && !stack.is_empty() {
                        *attachment = Some(ParsedDatum { value, location });
                        return Ok(None);
                    }
                }
            }
        }
    }
    fn scalar_datum(
        &mut self,
        state: &mut DatumState,
        remaining: &mut usize,
    ) -> Result<Option<ParsedDatum>> {
        let token = state.scalar.as_mut().unwrap();
        let value = match &mut token.value {
            Scalar::String(literal) => self.string_slice(literal)?,
            Scalar::Atom(atom) => atom.read(self, token.start)?,
            Scalar::Character(character) => character.read(self, token.start)?,
        };
        let Poll::Ready(value) = value else {
            return Ok(None);
        };
        let location = (self.located && state.discards == 0).then(|| {
            (
                self.location_span(token.start, self.at, token.position),
                Vec::new(),
            )
        });
        state.scalar = None;
        self.attach_datum(state, ParsedDatum { value, location }, remaining)
    }

    fn string_slice(&mut self, literal: &mut StringLiteral) -> Result<Poll<Datum>> {
        for _ in 0..256 {
            if let StringPhase::AfterLine = literal.phase {
                if self.peek()?.is_some_and(intraline) {
                    self.take()?;
                    continue;
                }
                literal.phase = StringPhase::Text;
            }
            let c = self.take()?.ok_or_else(|| match literal.phase {
                StringPhase::Escape => self.incomplete("Unclosed string escape"),
                StringPhase::Hex(_) => self.incomplete("Unclosed inline hex escape"),
                StringPhase::BeforeLine => self.error("Expected continuation line ending"),
                _ => self.incomplete("Unclosed string"),
            })?;
            let decoded = match &mut literal.phase {
                StringPhase::Text => match c {
                    '"' => {
                        return Ok(Poll::Ready(Datum::String(core::mem::take(
                            &mut literal.text,
                        ))));
                    }
                    '\\' => {
                        literal.phase = StringPhase::Escape;
                        continue;
                    }
                    '\r' => {
                        self.finish_cr()?;
                        '\n'
                    }
                    '\u{85}' | '\u{2028}' => '\n',
                    _ => c,
                },
                StringPhase::Escape | StringPhase::BeforeLine if intraline(c) => {
                    literal.phase = StringPhase::BeforeLine;
                    continue;
                }
                StringPhase::Escape | StringPhase::BeforeLine if line_ending(c) => {
                    if c == '\r' {
                        self.finish_cr()?;
                    }
                    literal.phase = StringPhase::AfterLine;
                    continue;
                }
                StringPhase::BeforeLine => {
                    return Err(self.error("Expected continuation line ending"));
                }
                StringPhase::Escape => {
                    literal.phase = StringPhase::Text;
                    match c {
                        'a' => '\u{7}',
                        'b' => '\u{8}',
                        't' => '\t',
                        'n' => '\n',
                        'v' => '\u{b}',
                        'f' => '\u{c}',
                        'r' => '\r',
                        '"' | '\\' => c,
                        'x' => {
                            literal.phase = StringPhase::Hex(HexScalar::default());
                            continue;
                        }
                        _ => return Err(self.error("Unknown string escape")),
                    }
                }
                StringPhase::Hex(scalar) => {
                    if c != ';' {
                        if !scalar.push(c) {
                            return Err(self.error("Invalid Unicode escape"));
                        }
                        continue;
                    }
                    let c = scalar
                        .finish()
                        .ok_or_else(|| self.error("Invalid Unicode scalar"))?;
                    literal.phase = StringPhase::Text;
                    c
                }
                StringPhase::AfterLine => unreachable!(),
            };
            push_char(&mut literal.text, decoded)?;
            if literal.text.len() > self.limits.source_bytes {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "String size limit exceeded",
                ));
            }
        }
        Ok(Poll::Pending)
    }

    fn finish_cr(&mut self) -> Result<()> {
        if self.peek()?.is_some_and(|c| matches!(c, '\n' | '\u{85}')) {
            self.take()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn prefixed_integer_conversion_rounds_binary64_at_even_ties_and_overflow() {
        for bits in [53, 63, 64, 65, 127, 255, 511, 1000, 1023, 1024] {
            let high = num_bigint::BigInt::from(1u8) << bits;
            let half = num_bigint::BigInt::from(1u8) << (bits - 53);
            for k in [1, 3] {
                for delta in [-1, 0, 1] {
                    let magnitude: num_bigint::BigInt = &high + &half * k + delta;
                    for sign in ["", "-"] {
                        let input = format!("#x#i{sign}{}{magnitude:x}", "0".repeat(260));
                        let signed = if sign == "-" {
                            -&magnitude
                        } else {
                            magnitude.clone()
                        };
                        let expected =
                            Number::Exact(num_rational::BigRational::from_integer(signed)).as_f64();
                        let v = DatumReader::new("round.ss", &input, Limits::default())
                            .unwrap()
                            .read_next()
                            .unwrap()
                            .unwrap();
                        let Datum::Number(Number::Inexact(actual)) = v.value else {
                            panic!("expected binary64")
                        };
                        assert_eq!(actual.to_bits(), expected.to_bits(), "{input}");
                    }
                }
            }
        }
    }

    #[test]
    fn prefixed_integer_conversion_yields_and_preserves_scalar_bits_and_span() {
        use core::num::NonZeroUsize;
        for (prefix, alphabet) in [
            ("#b", "10110101"),
            ("#e#O-", "12345670"),
            ("#X#e+", "eFbCA012"),
            ("#e-", "12345670"),
            ("#D", "98701234"),
            ("#I#x-", "0"),
            ("#X#i", "F"),
            ("#b#I-", "1011"),
        ] {
            let text = format!("{prefix}{}", alphabet.repeat(2003));
            let mut reader = DatumReader::new("radix.ss", &text, Limits::default()).unwrap();
            while reader.at < text.len() {
                assert!(
                    reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending(),
                    "{prefix}"
                );
            }
            for _ in 0..4 {
                assert!(
                    reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending(),
                    "{prefix}"
                );
            }
            let observed = reader.read_next().unwrap().unwrap();
            let expected = Number::parse_radix(&text, Limits::default().number_bits, 10)
                .unwrap()
                .unwrap();
            match (&observed.value, &expected) {
                (Datum::Number(Number::Inexact(a)), Number::Inexact(b)) => {
                    assert_eq!(a.to_bits(), b.to_bits())
                }
                _ => assert_eq!(observed.value, Datum::Number(expected)),
            }
            assert_eq!(
                (observed.span.start_byte, observed.span.end_byte),
                (0, text.len())
            );
        }
    }

    #[test]
    fn exact_rectangular_components_can_cancel_after_the_token_is_scanned() {
        use core::num::NonZeroUsize;
        let digits = "1279".repeat(700);
        for literal in [
            format!("#e0.{digits}+1i"),
            format!("#e1-0.{digits}i"),
            format!("#e+0.{digits}I"),
            format!("#e-0.{digits}e-2+0.{digits}|53i"),
            String::from("#e1+1e-1900i"),
        ] {
            let cancel = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "complex.ss",
                &literal,
                Limits::default(),
                cancel.clone(),
            )
            .unwrap();
            while reader.at < literal.len() {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            // Advance beyond both scans so cancellation reaches numeric conversion.
            for _ in 0..(literal.len().div_ceil(256) * 2 + 8) {
                assert!(
                    reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending(),
                    "{literal}"
                );
            }
            cancel.cancel();
            let err = reader.read_slice(NonZeroUsize::MIN).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Cancelled);
            let expected = Number::parse_radix(&literal, Limits::default().number_bits, 10)
                .unwrap()
                .unwrap();
            let mut retry = DatumReader::new("complex.ss", &literal, Limits::default()).unwrap();
            let value = retry.read_next().unwrap().unwrap();
            assert_eq!(value.span.end_byte, literal.len());
            assert_eq!(value.value, Datum::Number(expected));
        }
    }

    #[test]
    fn polar_integer_and_rational_parts_yield_after_the_token_scan() {
        let digits = "731".repeat(380);
        for text in [
            format!("#e0@{digits}"),
            format!("{digits}@-0"),
            format!("1/{digits}@+0"),
            format!("#x1@-1/{digits}"),
            format!("#i-1/{digits}@+1/{digits}"),
        ] {
            let expected = Number::parse_radix(&text, Limits::default().number_bits, 10)
                .unwrap()
                .unwrap();
            let cancel = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "polar.ss",
                &text,
                Limits::default(),
                cancel.clone(),
            )
            .unwrap();
            while reader.at < text.len() {
                assert!(
                    reader
                        .read_slice(core::num::NonZeroUsize::MIN)
                        .unwrap()
                        .is_pending()
                );
            }
            for _ in 0..3 {
                assert!(
                    reader
                        .read_slice(core::num::NonZeroUsize::MIN)
                        .unwrap()
                        .is_pending()
                );
            }
            cancel.cancel();
            assert_eq!(
                reader
                    .read_slice(core::num::NonZeroUsize::MIN)
                    .unwrap_err()
                    .kind,
                ErrorKind::Cancelled
            );
            let value = DatumReader::new("polar.ss", &text, Limits::default())
                .unwrap()
                .read_next()
                .unwrap()
                .unwrap();
            assert_eq!(value.span.end_byte, text.len());
            let Datum::Number(actual) = value.value else {
                panic!("expected a number")
            };
            assert_eq!(actual.write(), expected.write());
        }
    }

    #[test]
    fn rational_complex_components_yield_after_scanning_and_can_be_cancelled() {
        use core::num::NonZeroUsize;
        let digits = "1279".repeat(700);
        for text in [
            format!("1-1/{digits}i"),
            format!("-{digits}/3+2i"),
            format!("#E+1/{digits}I"),
            format!("#x-1/{digits}+3/{digits}i"),
            format!("#i#d-0/{digits}+1/{digits}i"),
            format!("1/{digits}-i"),
        ] {
            let expected = Number::parse_radix(&text, Limits::default().number_bits, 10)
                .unwrap()
                .unwrap();
            let cancel = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "rational.ss",
                &text,
                Limits::default(),
                cancel.clone(),
            )
            .unwrap();
            while reader.at < text.len() {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            for _ in 0..5 {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            cancel.cancel();
            assert_eq!(
                reader.read_slice(NonZeroUsize::MIN).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            let mut retry = DatumReader::new("rational.ss", &text, Limits::default()).unwrap();
            let datum = retry.read_next().unwrap().unwrap();
            assert_eq!(datum.span.end_byte, text.len());
            let Datum::Number(value) = datum.value else {
                panic!("expected a number")
            };
            assert_eq!(value.write(), expected.write());
        }
    }

    #[test]
    fn integer_components_yield_after_scanning_and_preserve_the_numeric_value() {
        use core::num::NonZeroUsize;
        let digits = "1873".repeat(950);
        let hex = "aF07".repeat(950);
        for text in [
            format!("-{digits}/3"),
            format!("#e#X+{hex}/{hex}"),
            format!("#o-7/1{}", "0".repeat(3999)),
            format!("#i#b-{}0/1", "0".repeat(4000)),
            format!("#x#i-{}1-{}0i", "0".repeat(2000), "0".repeat(2000)),
            format!("{digits}-{digits}i"),
            format!("+{digits}i"),
            format!("#x-{hex}I"),
        ] {
            let mut reader = DatumReader::new("components.ss", &text, Limits::default()).unwrap();
            while reader.at < text.len() {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            for _ in 0..4 {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            let expected = Number::parse_radix(&text, Limits::default().number_bits, 10)
                .unwrap()
                .unwrap();
            let observed = reader.read_next().unwrap().unwrap();
            assert_eq!(observed.span.end_byte, text.len());
            let Datum::Number(actual) = observed.value else {
                panic!("expected number")
            };
            assert_eq!(actual, expected);
            assert_eq!(actual.write(), expected.write());
        }
    }

    #[test]
    fn decimal_conversion_matches_numeric_parser_costs_limits_and_error_priority() {
        let negative = format!("-{}", "9".repeat(2049));
        let oversized = format!("1{}", "0".repeat(300));
        let zero = "0".repeat(2050);
        let invalid = format!("{}z", "8".repeat(1500));
        let binary = format!("#I#b-{}1", "0".repeat(1000));
        let octal = format!("#O#e-{}", "207".repeat(300));
        let hex = format!("#x#I-{}", "0".repeat(302));
        let bad_prefix = format!("#x#x{}", "1".repeat(300));
        let bad_digit = format!("#O{}8", "1".repeat(300));
        let unknown = format!("#x-{}g", "1".repeat(300));
        let mixed = format!("#x{}/2", "e".repeat(300));
        for (text, bits) in [
            (&format!("#e{negative}e-5"), 9000),
            (&format!("#E#d+.{zero}125"), 9000),
            (&format!("#e0.{zero}0E+99999999999999999999999999"), 0),
            (&format!("#e{zero}1e+2147483649"), 4),
            (&format!("#e{zero}1e-2147483648"), 4),
            (&format!("#e{negative}.5000s2"), 9000),
            (&format!("#e{zero}1e+999999999999999999999999"), 9000),
            (&format!("#e{zero}1e-"), 0),
            (&format!("#e{zero}1|99"), 300),
            (&format!("#E-0.{}|00053", &negative[1..]), 2000),
            (&format!("#e0.{}|1", &negative[1..]), 2),
            (&format!("#E{zero}0.5d-3|19"), 1200),
            (&format!("#e1.{zero}25|0"), 0),
            (&format!("#e0.{zero}|1048576"), 0),
            (&format!("#e0.{zero}|53x"), 4),
            (&format!("#e0.{zero}e+|3"), 4),
            (&format!("#e0.{zero}|53|1"), 4),
            (&format!("#e0.{zero}|"), 4),
            (&format!("#e1+0.{zero}271i"), 9000),
            (&format!("#e-0.{}-2.5i", &negative[1..]), 3000),
            (&format!("#d#e+0.{}I", &negative[1..]), 3000),
            (&format!("#e.25+0.{zero}12e-23|13i"), 3000),
            (&format!("#e-0.{zero}1|0-i"), 2000),
            (&format!("#e{zero}.25+1/0i"), 2000),
            (&format!("#e{zero}.25+0.2.3i"), 2000),
            (&format!("#e{zero}.25+3e-+2i"), 2000),
            (&format!("#e{zero}.25+1@2i"), 2000),
            (&String::from("#e1+1e-225i"), 2000),
            (&format!("#e{zero}4|53+3i"), 64),
            (&format!("#e{zero}1L+2i"), 300),
            (&format!("#e{zero}1d-2-4i"), 300),
            (&format!("#e{zero}1d+{}4", "0".repeat(300)), 64),
            (&format!("#e{zero}.500d-3"), 1),
            (&format!("#e{zero}.500d-300"), 1100),
            (&format!("#e{zero}1.e+2000"), 8000),
            (&format!("#e.{zero}0.0"), 10),
            (&negative, 9000),
            (&oversized, 16),
            (&zero, 1),
            (&invalid, 0),
            (&binary, 1),
            (&octal, 3000),
            (&hex, 1),
            (&bad_prefix, 1),
            (&bad_digit, 0),
            (&unknown, 0),
            (&mixed, 9999),
            (&format!("-{zero}/3"), 1),
            (&format!("#i-{zero}/7"), 4),
            (&format!("{negative}/0"), 1),
            (&format!("{negative}/"), 0),
            (&format!("{negative}/-3"), 0),
            (&format!("{negative}/1/2"), 0),
            (&format!("{negative}+2"), 0),
            (&format!("{negative}+32i"), 16),
            (&format!("+1/{zero}7i"), 8),
            (&format!("{negative}/3-1/{zero}7i"), 9000),
            (&format!("#i-0/{zero}7+2/3i"), 1),
            (&format!("#d#e1/{zero}3-i"), 4),
            (&format!("#x-{zero}f/e+1/eI"), 4),
            (&format!("#e#b+{zero}11/101I"), 4),
            (&format!("{zero}3/0+1/0i"), 0),
            (&format!("{zero}3/-2i"), 0),
            (&format!("{zero}3/+1/2i"), 12),
            (&format!("{zero}3/2+4/i"), 12),
            (&format!("{zero}3/2+1//4i"), 12),
            (&format!("#b1/{zero}3+2/2i"), 12),
            (&format!("{zero}-3i"), 4),
            (&format!("#x+{zero}ai"), 80),
            (&format!("+{zero}i-4"), 16),
            (&format!("1e+{zero}2i"), 64),
            (&octal, 12),
        ] {
            let limits = Limits {
                number_bits: bits,
                ..Limits::default()
            };
            let reference_budget = crate::resources::ResourceBudget::new(limits.resources).unwrap();
            let expected =
                Number::parse_radix_with_resources(text, bits, 10, Some(&reference_budget), None);
            let budget = crate::resources::ResourceBudget::new(limits.resources).unwrap();
            let mut parser = Reader {
                budget: Some(&budget),
                source: Cow::Borrowed(text),
                at: 0,
                nodes: 0,
                limits: &limits,
                cancellation: None,
                located: false,
                source_text: None,
                stream: None,
                input: None,
            };
            let mut atom = atom::Atom::default();
            let result = loop {
                match atom.read(&mut parser, 0) {
                    Ok(Poll::Pending) => continue,
                    Ok(Poll::Ready(value)) => break Ok(value),
                    Err(err) => break Err(err),
                }
            };
            match (expected, result) {
                (Ok(Some(number)), Ok(Datum::Number(read))) => assert_eq!(read, number),
                (Err(reference), Err(observed)) => {
                    assert_eq!(observed.kind, reference.kind);
                    assert_eq!(observed.message, reference.message);
                }
                other => panic!("unexpected numeric result {other:?}"),
            }
            assert_eq!(budget.usage(), reference_budget.usage());
        }
    }

    #[test]
    fn decimal_conversion_yields_after_scanning_and_preserves_value_and_span() {
        for sign in ["", "+", "-"] {
            for digits in ["987654321".repeat(512), "0".repeat(4096) + "42"] {
                let text = format!("{sign}{digits}");
                let expected = Number::parse_radix(&text, Limits::default().number_bits, 10)
                    .unwrap()
                    .unwrap();
                let mut reader = DatumReader::new("decimal.ss", &text, Limits::default()).unwrap();
                while reader.at < text.len() {
                    assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
                }
                for _ in 0..4 {
                    assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
                }
                let value = reader.read_next().unwrap().unwrap();
                assert_eq!(value.value, Datum::Number(expected));
                assert_eq!(
                    (value.span.start_byte, value.span.end_byte),
                    (0, text.len())
                );
                assert!(reader.read_next().unwrap().is_none());
            }
        }
    }

    #[test]
    fn sliced_atom_builds_long_diagnostics_in_cancellable_utf8_chunks() {
        let text = format!("a|{}\\x41;", "尾😀".repeat(600));
        for cancel_during_error in [true, false] {
            let token = crate::Cancellation::default();
            let mut reader =
                DatumReader::with_cancellation("bad.ss", &text, Limits::default(), token.clone())
                    .unwrap();
            while reader.at < text.len() {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            for _ in 0..3 {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
                assert_eq!(reader.at, text.len());
            }
            if cancel_during_error {
                token.cancel();
            }
            let e = reader.read_next().unwrap_err();
            if cancel_during_error {
                assert_eq!(e.kind, ErrorKind::Cancelled);
            } else {
                assert_eq!(e.message, format!("Invalid R6RS identifier: {text}"));
                assert_eq!(e.span.unwrap().start_byte, text.len());
            }
        }
    }

    #[test]
    fn sliced_atom_limits_each_scan_and_preserves_spans_and_budget() {
        let plain = "界".repeat(1501);
        let escape = format!("\\x{}41;", "0".repeat(1301));
        let arrow = format!("->{plain}{escape}");
        let raw = format!(
            "#;{plain} (#;{escape} {arrow} #\\x{}41 #x#e2a) 7",
            "0".repeat(1300)
        );
        let make = || {
            DatumReader::with_resources(
                "atoms.ss",
                &raw,
                Limits::default(),
                crate::Cancellation::default(),
            )
            .unwrap()
        };
        let mut full = make();
        let reference = full.read_all().unwrap();
        assert_eq!(
            reference[0].children[0].value,
            Datum::Symbol(format!("->{plain}A"))
        );
        assert_eq!(
            reference[0].children[0].span.start_byte,
            raw.find(&arrow).unwrap()
        );
        assert_eq!(
            reference[0].children[0].span.end_byte,
            raw.find(&arrow).unwrap() + arrow.len()
        );
        assert_eq!(reference[0].children[1].value, Datum::Character('A'));
        assert_eq!(reference[0].children[2].value.write(), "42");
        for width in [1, 3, 7] {
            let mut sliced = make();
            let mut forms = Vec::new();
            let mut yields = 0;
            loop {
                let start = sliced.at;
                let item = sliced
                    .read_slice(NonZeroUsize::new(width).unwrap())
                    .unwrap();
                let consumed = raw[start..sliced.at].chars().count();
                assert!(consumed <= 265 * width, "width {width} consumed {consumed}");
                match item {
                    Poll::Pending => yields += 1,
                    Poll::Ready(Some(form)) => forms.push(form),
                    Poll::Ready(None) => break,
                }
            }
            assert!(yields > 0);
            assert_eq!(forms, reference);
            assert_eq!(
                sliced.budget.as_ref().unwrap().usage(),
                full.budget.as_ref().unwrap().usage()
            );
        }
    }

    #[test]
    fn sliced_atom_can_cancel_during_names_hex_digits_and_escapes() {
        for text in [
            "名".repeat(2000),
            format!("->{}", "a".repeat(2000)),
            format!("\\x{}41;", "0".repeat(2000)),
            format!("#\\x{}41", "0".repeat(2000)),
            format!("#x{}", "0".repeat(2000)),
        ] {
            let cancel = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "cancel.ss",
                &text,
                Limits::default(),
                cancel.clone(),
            )
            .unwrap();
            for _ in 0..3 {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            let at = reader.at;
            assert!((1..text.len()).contains(&at));
            cancel.cancel();
            assert_eq!(reader.read_next().unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(reader.at, at);
        }
    }

    #[test]
    fn sliced_atom_preserves_lexical_error_order_location_and_delimiter() {
        let prefix = "a".repeat(1024);
        for (suffix, consumed, message, incomplete) in [
            ("\\", 1, "Expected inline identifier hex escape", true),
            ("\\q", 1, "Expected inline identifier hex escape", false),
            ("\\x00", 4, "Unclosed inline hex escape", true),
            ("\\xD800;", 7, "Invalid Unicode scalar", false),
            ("|\\xg; tail", 4, "Invalid Unicode escape", false),
            ("| tail", 1, "Invalid R6RS identifier: ", false),
        ] {
            let text = format!("{prefix}{suffix}");
            let mut reader = DatumReader::new("bad.ss", &text, Limits::default()).unwrap();
            assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            let e = reader.read_next().unwrap_err();
            let end = prefix.len() + consumed;
            assert!(e.message.starts_with(message), "{:?}", e.message);
            assert_eq!(e.kind, ErrorKind::Reader);
            assert_eq!(e.incomplete, incomplete);
            assert_eq!(reader.at, end);
            assert_eq!(e.span.unwrap().start_byte, end);
            if message.starts_with("Invalid R6RS") {
                assert_eq!(e.message, format!("{message}{}", &text[..end]));
            }
        }
    }

    #[test]
    fn sliced_string_keeps_escapes_offsets_and_one_datum_charge() {
        let run = "界😀".repeat(300);
        let padding = " ".repeat(730);
        let zeros = "0".repeat(650);
        let literal = format!("\"{run}\\x{zeros}41;\\{padding}\r\u{85}{padding}Z\r\nx\"");
        let text = format!("#;{literal} (#;{literal} {literal}) 42");
        let make = || {
            DatumReader::with_resources(
                "strings.ss",
                &text,
                Limits::default(),
                crate::Cancellation::default(),
            )
            .unwrap()
        };
        let mut full = make();
        let expected = full.read_all().unwrap();
        assert_eq!(
            expected[0].children[0].value,
            Datum::String(format!("{run}AZ\nx"))
        );
        let span = &expected[0].children[0].span;
        assert_eq!(span.start_byte, text.rfind(&literal).unwrap());
        assert_eq!(span.end_byte, span.start_byte + literal.len());
        let mut sliced = make();
        let mut items = Vec::new();
        let mut yields = 0;
        loop {
            let start = sliced.at;
            let result = sliced.read_slice(NonZeroUsize::MIN).unwrap();
            let advanced = text[start..sliced.at].chars().count();
            assert!(
                advanced <= 264,
                "single step consumed {advanced} characters"
            );
            match result {
                Poll::Pending => yields += 1,
                Poll::Ready(Some(item)) => items.push(item),
                Poll::Ready(None) => break,
            }
        }
        assert!(yields > 25);
        assert_eq!(items, expected);
        assert_eq!(sliced.budget.unwrap().usage(), full.budget.unwrap().usage());
    }

    #[test]
    fn sliced_string_can_cancel_inside_each_long_lexical_phase() {
        for part in [
            "q".repeat(1200),
            format!("\\x{}41;", "0".repeat(1200)),
            format!("\\{}\n", " ".repeat(1200)),
            format!("\\\r\n{}", " ".repeat(1200)),
        ] {
            let text = format!("\"{part}\"");
            let token = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "cancel-string.ss",
                &text,
                Limits::default(),
                token.clone(),
            )
            .unwrap();
            for _ in 0..2 {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            let offset = reader.at;
            assert!((2..text.len() - 1).contains(&offset));
            token.cancel();
            assert_eq!(reader.read_next().unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(reader.at, offset);
        }
    }

    #[test]
    fn sliced_string_reports_exact_errors_after_a_boundary() {
        for (suffix, message, incomplete) in [
            ("", "Unclosed string", true),
            ("\\", "Unclosed string escape", true),
            ("\\x000", "Unclosed inline hex escape", true),
            ("\\x;", "Invalid Unicode scalar", false),
            ("\\x110000", "Invalid Unicode escape", false),
            ("\\  ", "Expected continuation line ending", false),
            ("\\  a", "Expected continuation line ending", false),
            ("\\q", "Unknown string escape", false),
        ] {
            let text = format!("\"{}{suffix}", "界".repeat(512));
            let mut reader = DatumReader::new("bad-string.ss", &text, Limits::default()).unwrap();
            assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            let failure = reader.read_next().unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Reader);
            assert_eq!(failure.message.as_str(), message);
            assert_eq!(failure.incomplete, incomplete);
            let span = failure.span.unwrap();
            assert_eq!((span.start_byte, span.end_byte), (text.len(), text.len()));
        }
    }

    #[test]
    fn sliced_trivia_resumes_at_the_same_span_and_charges_each_datum_once() {
        let mut text = format!("({}#; 123 #!r6rs #|", " ".repeat(767));
        text.push_str(&"界".repeat(511));
        text.push_str("#|nested|#|#;");
        text.push_str(&"x".repeat(512));
        text.push_str("\r\u{85}  #t) 42");
        let mut reader = DatumReader::with_resources(
            "trivia.ss",
            &text,
            Limits::default(),
            crate::Cancellation::default(),
        )
        .unwrap();
        let mut baseline = DatumReader::with_resources(
            "trivia.ss",
            &text,
            Limits::default(),
            crate::Cancellation::default(),
        )
        .unwrap();
        let mut pending = 0;
        let form = loop {
            match reader.read_slice(NonZeroUsize::MIN).unwrap() {
                Poll::Pending => pending += 1,
                Poll::Ready(form) => break form.unwrap(),
            }
        };
        assert!(pending >= 7);
        assert_eq!(form, baseline.read_next().unwrap().unwrap());
        assert_eq!(form.value.write(), "(#t)");
        assert_eq!(form.children[0].span.start_byte, text.find("#t").unwrap());
        assert_eq!(
            (form.children[0].span.line, form.children[0].span.column),
            (2, 3)
        );
        assert_eq!(reader.read_all().unwrap(), baseline.read_all().unwrap());
        let usage = reader.budget.as_ref().unwrap().usage();
        assert_eq!(usage, baseline.budget.as_ref().unwrap().usage());
        let compact = "(#; 123 #t) 42";
        let mut short = DatumReader::with_resources(
            "trivia.ss",
            compact,
            Limits::default(),
            crate::Cancellation::default(),
        )
        .unwrap();
        let before_short = short.budget.as_ref().unwrap().usage();
        short.read_all().unwrap();
        let after_short = short.budget.as_ref().unwrap().usage();
        let fresh = DatumReader::with_resources(
            "trivia.ss",
            &text,
            Limits::default(),
            crate::Cancellation::default(),
        )
        .unwrap();
        let before_long = fresh.budget.as_ref().unwrap().usage();
        assert_eq!(
            usage.work_units - before_long.work_units,
            after_short.work_units - before_short.work_units
        );
        assert_eq!(
            usage.allocation_bytes - before_long.allocation_bytes,
            after_short.allocation_bytes - before_short.allocation_bytes
        );
    }

    #[test]
    fn long_trivia_can_be_cancelled_or_finished_with_read_next() {
        for text in [
            " ".repeat(2048),
            format!(";{}", "x".repeat(2048)),
            format!("#|{}|#", "x".repeat(2048)),
        ] {
            let token = crate::Cancellation::default();
            let mut reader = DatumReader::with_cancellation(
                "trivia.ss",
                &text,
                Limits::default(),
                token.clone(),
            )
            .unwrap();
            assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            assert!(reader.at > 0 && reader.at < text.len());
            token.cancel();
            assert_eq!(reader.read_next().unwrap_err().kind, ErrorKind::Cancelled);
            let mut reader = DatumReader::new("trivia.ss", &text, Limits::default()).unwrap();
            assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            assert!(reader.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn post_scan_identifier_checks_literal_and_escaped_scalars() {
        let limits = Limits::default();
        for (text, expected) in [
            ("λ".repeat(1024), "λ".repeat(1024)),
            (format!("x\\x{}41;尾", "0".repeat(1024)), "xA尾".into()),
            (
                format!("{}\\x3bb;", "a".repeat(1024)),
                format!("{}λ", "a".repeat(1024)),
            ),
        ] {
            let cancel = crate::Cancellation::after_polls(2).0;
            assert_eq!(
                read_with_cancellation(&text, &limits, &cancel)
                    .unwrap_err()
                    .kind,
                ErrorKind::Cancelled
            );
            assert_eq!(read(&text, &limits).unwrap(), [Datum::Symbol(expected)]);
        }
    }

    #[test]
    fn post_scan_location_copy_can_cancel_and_retry_a_wide_dotted_list() {
        let value = Datum::List(
            alloc::vec![Datum::Boolean(true); 2048],
            Some(Box::new(Datum::Vector(alloc::vec![Datum::Character('尾')]))),
        );
        let cancel = crate::Cancellation::after_polls(3).0;
        assert_eq!(
            value.copy_for_location(Some(&cancel)).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(value.copy_for_location(None).unwrap(), value);
    }

    struct Input {
        text: String,
        at: usize,
        peeks: usize,
        takes: usize,
        cancellation: crate::Cancellation,
        cancel_at: usize,
        cancel_peek_at: usize,
    }
    impl Input {
        fn new(text: &str) -> Self {
            Self {
                text: text.into(),
                at: 0,
                peeks: 0,
                takes: 0,
                cancellation: crate::Cancellation::default(),
                cancel_at: usize::MAX,
                cancel_peek_at: usize::MAX,
            }
        }
    }
    impl DatumInput for Input {
        fn peek(&mut self, ahead: usize) -> Result<Option<char>> {
            assert!(ahead < 6, "unbounded lookahead");
            self.peeks += 1;
            if self.at == self.cancel_peek_at {
                self.cancellation.cancel();
            }
            Ok(self.text[self.at..].chars().nth(ahead))
        }
        fn take(&mut self) -> Result<Option<char>> {
            let next = self.text[self.at..].chars().next();
            if let Some(c) = next {
                self.at += c.len_utf8();
                self.takes += 1;
                if self.at == self.cancel_at {
                    self.cancellation.cancel();
                }
            }
            Ok(next)
        }
    }
    fn reader(text: &str, limits: Limits) -> StreamDatumReader<Input> {
        StreamDatumReader::new(
            "stream.ss",
            Input::new(text),
            limits,
            crate::Cancellation::default(),
        )
        .unwrap()
    }
    fn same_tree(actual: &LocatedDatum, expected: &LocatedDatum) {
        assert_eq!(actual.value, expected.value);
        let mut span = expected.span.clone();
        span.source = None;
        assert_eq!(actual.span, span);
        assert_eq!(actual.children.len(), expected.children.len());
        for (a, b) in actual.children.iter().zip(&expected.children) {
            same_tree(a, b);
        }
    }
    fn sliced_next(
        input: &mut StreamDatumReader<Input>,
        steps: usize,
    ) -> Result<Option<LocatedDatum>> {
        for _ in 0..1_000_000 {
            if let Poll::Ready(item) = input.read_slice(NonZeroUsize::new(steps).unwrap())? {
                return Ok(item);
            }
        }
        panic!("stream reader did not finish");
    }

    #[test]
    fn streamed_slices_preserve_offsets_and_can_finish_synchronously() {
        let source = format!(
            "{}#!r6rs #;(gone #;x y)\r\u{85}'[α #((1 . 2) \"é\") #vu8(0 255)]\n{} 71",
            " ".repeat(5000),
            ";line\r\n".repeat(650)
        );
        for steps in [1, 5, 64] {
            let mut stream = reader(&source, Limits::default());
            let mut expected = reader(&source, Limits::default());
            assert!(stream.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            for _ in 0..3 {
                assert_eq!(
                    sliced_next(&mut stream, steps).unwrap(),
                    expected.read_next().unwrap()
                );
            }
            let mut mixed = reader(&source, Limits::default());
            let mut expected = reader(&source, Limits::default());
            assert!(mixed.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            assert_eq!(mixed.read_next().unwrap(), expected.read_next().unwrap());
            assert_eq!(
                sliced_next(&mut mixed, steps).unwrap(),
                expected.read_next().unwrap()
            );
            assert!(mixed.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn streamed_slices_split_unknown_width_and_cancel_between_moves() {
        let source = format!("#({}#;discard 42) 71", "(x . 1) ".repeat(2050));
        let mut sync = reader(&source, Limits::default());
        let expected = sync.read_next().unwrap().unwrap();
        for stop in [true, false] {
            let mut input = reader(&source, Limits::default());
            let mut saw_transfer = false;
            let steps = NonZeroUsize::new(9).unwrap();
            loop {
                match input.read_slice(steps).unwrap() {
                    Poll::Ready(value) => {
                        assert_eq!(value.unwrap(), expected);
                        break;
                    }
                    Poll::Pending => {
                        if input.pending.as_ref().unwrap().state.prefix_move.is_some() {
                            saw_transfer = true;
                            if stop {
                                let consumed = input.input.takes;
                                input.cancellation.cancel();
                                let failure = input.read_slice(steps).unwrap_err();
                                assert_eq!(failure.kind, ErrorKind::Cancelled);
                                assert!(failure.span.is_some());
                                assert_eq!(input.input.takes, consumed);
                                assert!(input.pending.is_none());
                                break;
                            }
                        }
                    }
                }
            }
            assert!(saw_transfer);
            if !stop {
                assert_eq!(input.read_next().unwrap().unwrap().value.write(), "71");
                assert!(input.read_next().unwrap().is_none());
            }
        }
    }

    #[test]
    fn streamed_slices_keep_errors_and_share_one_datum_budget() {
        for (source, limits) in [
            (" \r\n(block #vu8(999)) 71".into(), Limits::default()),
            ("#;#;".into(), Limits::default()),
            (format!("{}[1)", " ".repeat(5000)), Limits::default()),
            (
                format!("({})", "1 ".repeat(120)),
                Limits {
                    resources: crate::ResourceLimits {
                        work_units: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
        ] {
            let mut sync = reader(&source, limits.clone());
            let expected = sync.read_next().unwrap_err();
            for steps in [1, 3, 32] {
                let mut stream = reader(&source, limits.clone());
                let actual = sliced_next(&mut stream, steps).unwrap_err();
                assert_eq!(
                    (actual.kind, actual.message, actual.span, actual.offset),
                    (
                        expected.kind,
                        expected.message.clone(),
                        expected.span.clone(),
                        expected.offset
                    )
                );
                assert!(stream.pending.is_none());
                assert_eq!(stream.input.takes, sync.input.takes);
            }
        }
    }
    #[test]
    fn wide_character_literals_count_once_and_preserve_source_spans() {
        let unit = r#"#;#\space #\)#\; #\λ #\😀 #\x41 #\newline "#;
        for (open, close) in [("(", ")"), ("#(", ")"), ("[", "]")] {
            let source = format!("{open}{}{close} 71", unit.repeat(2048));
            let mut input = DatumReader::new("stream.ss", &source, Limits::default()).unwrap();
            let mut moved = false;
            let actual = loop {
                if let Poll::Ready(form) = input.read_slice(NonZeroUsize::new(7).unwrap()).unwrap()
                {
                    break form.unwrap();
                }
                moved |= input
                    .pending
                    .as_ref()
                    .is_some_and(|(_, state)| state.prefix_move.is_some());
            };
            assert!(moved);
            let chars = [')', ';', 'λ', '😀', 'A', '\n'];
            assert_eq!(actual.children.len(), chars.len() * 2048);
            for (child, expected) in actual.children.iter().zip(chars.into_iter().cycle()) {
                assert_eq!(child.value, Datum::Character(expected));
            }
            let expected = reader(&source, Limits::default())
                .read_next()
                .unwrap()
                .unwrap();
            same_tree(&expected, &actual);
            assert_eq!(input.read_next().unwrap().unwrap().value.write(), "71");
            assert!(input.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn wide_sequence_hint_matches_incremental_input_and_all_source_spans() {
        for (open, close, width, middle, tail) in [
            ("(", ")", 255usize, "", ""),
            ("[", "]", 256, "", ""),
            ("#(", ")", 257, "", ""),
            ("(", ")", 2049, "", ". tail"),
            ("[", "]", 2049, "#| block #| nested |# |# #;ignored ", ""),
            (
                "#(",
                ")",
                2049,
                "; comment\n#!r6rs #;(lost) '(a [b]) \"x)\" #\\space ",
                "",
            ),
            ("(", ")", 4097, "λ ", ""),
            ("#(", ")", 8193, "", ""),
        ] {
            let text = format!(
                "{open}{}{middle}{}{tail}{close} 42",
                "#t ".repeat(256.min(width)),
                "#f ".repeat(width.saturating_sub(256))
            );
            let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
            let mut stream = reader(&text, Limits::default());
            while let Some(expected) = stream.read_next().unwrap() {
                let actual = loop {
                    if let Poll::Ready(item) =
                        sliced.read_slice(NonZeroUsize::new(13).unwrap()).unwrap()
                    {
                        break item.unwrap();
                    }
                };
                same_tree(&expected, &actual);
            }
            assert!(sliced.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn counted_datum_comments_keep_only_visible_values_and_their_positions() {
        let prefix = "#t ".repeat(128);
        let suffix = "#t #;#f ".repeat(4096);
        for (open, close) in [("(", ")"), ("#(", ")"), ("[", "]")] {
            for pad in [0, 254, 255, 256] {
                let text = format!(
                    r#"{open}{prefix}{}#; #; #f (inner #;42 "x)") #;#| #; |#"abc" {suffix}{close} 42"#,
                    " ".repeat(pad),
                );
                let mut input = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
                let mut streaming = reader(&text, Limits::default());
                let actual = loop {
                    if let Poll::Ready(item) =
                        input.read_slice(NonZeroUsize::new(3).unwrap()).unwrap()
                    {
                        break item.unwrap();
                    }
                };
                let items = actual.value.sequence().unwrap().0;
                assert_eq!(items.len(), 4224);
                assert!(
                    items
                        .iter()
                        .all(|value| matches!(value, Datum::Boolean(true)))
                );
                same_tree(&streaming.read_next().unwrap().unwrap(), &actual);
                assert_eq!(input.read_next().unwrap().unwrap().value.write(), "42");
                assert!(input.read_next().unwrap().is_none());
            }
        }
    }

    #[test]
    fn wide_string_hint_preserves_quotes_and_escapes_across_scan_boundaries() {
        for padding in [251, 252, 253, 254, 255, 256] {
            let prefix = format!("#({}#t", "#t ".repeat(127));
            let token = r#""a\" ) \\ 界""#;
            let body = format!(
                "{prefix} {}{token} {}",
                " ".repeat(padding),
                "\"\" ".repeat(2049)
            );
            for tail in [") 42", r#""unfinished"#, r#""\x110000;" )"#] {
                let text = format!("{body}{tail}");
                let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
                let mut incremental = reader(&text, Limits::default());
                loop {
                    let actual = loop {
                        match sliced.read_slice(NonZeroUsize::new(13).unwrap()) {
                            Ok(Poll::Pending) => {}
                            Ok(Poll::Ready(item)) => break Ok(item),
                            Err(e) => break Err(e),
                        }
                    };
                    match (incremental.read_next(), actual) {
                        (Ok(Some(reference)), Ok(Some(item))) => same_tree(&reference, &item),
                        (Ok(None), Ok(None)) if tail == ") 42" => break,
                        (Err(reference), Err(error)) if tail != ") 42" => {
                            assert_eq!(reference.kind, error.kind);
                            assert_eq!(reference.message, error.message);
                            break;
                        }
                        (reference, actual) => panic!("readers differ: {reference:?}, {actual:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn counted_line_comments_preserve_positions_and_ignore_their_contents() {
        let prefix = "#t ".repeat(128);
        for ending in [
            "\r", "\n", "\r\n", "\u{85}", "\r\u{85}", "\u{2028}", "\u{2029}",
        ] {
            for pad in [250, 251, 252, 253, 254, 255, 256] {
                // U+0145 and U+0128 end in bytes also present in Unicode line terminators.
                let comment = format!(";{}ŅĨ ( #; \" ) {ending}", "x".repeat(pad));
                let text = format!(
                    "#({prefix}{comment}{}) 42",
                    format!("\";\"; ) {ending}").repeat(3000)
                );
                let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
                let result = loop {
                    match sliced.read_slice(NonZeroUsize::new(17).unwrap()).unwrap() {
                        Poll::Ready(item) => break item.unwrap(),
                        Poll::Pending => {}
                    }
                };
                let mut stream = reader(&text, Limits::default());
                same_tree(&stream.read_next().unwrap().unwrap(), &result);
                assert_eq!(result.children.len(), 3128);
                assert_eq!(sliced.read_next().unwrap().unwrap().value.write(), "42");
                assert!(sliced.read_next().unwrap().is_none());
            }
        }
    }

    #[test]
    fn counted_block_comments_span_windows_and_preserve_locations() {
        let prefix = "#t ".repeat(128);
        for padding in [251, 252, 253, 254, 255, 256] {
            let comment = format!("#|{}#| ) ; 中 |# (#|#||#|#) |# ", "x".repeat(padding));
            let text = format!(
                "#({prefix}#t #t {comment}{}) 42",
                "#f #|(#|x|#)|# ".repeat(8193)
            );
            let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
            let mut stream = reader(&text, Limits::default());
            let mut moved = false;
            let result = loop {
                match sliced.read_slice(NonZeroUsize::new(7).unwrap()).unwrap() {
                    Poll::Ready(item) => break item.unwrap(),
                    Poll::Pending => {
                        moved |= sliced
                            .pending
                            .as_ref()
                            .is_some_and(|(_, s)| s.prefix_move.is_some());
                    }
                }
            };
            assert!(moved, "the outer vector must use its counted length");
            same_tree(&stream.read_next().unwrap().unwrap(), &result);
            assert_eq!(result.children.len(), 8323);
            assert_eq!(sliced.read_next().unwrap().unwrap().value.write(), "42");
            assert!(sliced.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn counted_line_comments_distinguish_datum_comments_before_the_next_line() {
        let text = format!("#({}#;#t #f {})", "#t ".repeat(128), "#t ".repeat(2048));
        let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
        let result = sliced.read_next().unwrap().unwrap();
        assert_eq!(result.children.len(), 2177);
        assert_eq!(result.children[128].value, Datum::Boolean(false));
        same_tree(
            &reader(&text, Limits::default())
                .read_next()
                .unwrap()
                .unwrap(),
            &result,
        );
    }

    #[test]
    fn nested_list_hint_moves_the_outer_vector_and_preserves_locations() {
        let element = r#"((#t) "中)\"(")"#;
        let text = format!("#({}) 42", format!("{element} ").repeat(8193));
        let mut sliced = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
        let mut moved = false;
        let result = loop {
            let value = sliced.read_slice(NonZeroUsize::new(7).unwrap()).unwrap();
            if let Poll::Ready(item) = value {
                break item.unwrap();
            }
            moved |= sliced
                .pending
                .as_ref()
                .is_some_and(|(_, state)| state.prefix_move.is_some());
        };
        assert!(moved, "outer vector should move a counted prefix");
        let mut stream = reader(&text, Limits::default());
        same_tree(&stream.read_next().unwrap().unwrap(), &result);
        assert_eq!(sliced.read_next().unwrap().unwrap().value.write(), "42");
        assert!(sliced.read_next().unwrap().is_none());
    }

    #[test]
    fn cancelled_prefix_move_retires_located_and_discarded_elements_in_steps() {
        for prefix in ["", "#;"] {
            let text = format!(
                "{prefix}#({}) 42",
                "\"abcdefghijklmnopqrstuvwxyz\" ".repeat(32768)
            );
            let token = crate::Cancellation::default();
            let mut reader =
                DatumReader::with_cancellation("move.ss", &text, Limits::default(), token.clone())
                    .unwrap();
            while reader
                .pending
                .as_ref()
                .is_none_or(|(_, state)| state.prefix_move.is_none())
            {
                assert!(reader.read_with_budget(&mut 1, true).unwrap().is_pending());
            }
            assert!(reader.read_with_budget(&mut 1, true).unwrap().is_pending());
            let at = reader.at;
            token.cancel();
            assert_eq!(
                reader.read_with_budget(&mut 1, true).unwrap_err().kind,
                ErrorKind::Cancelled
            );
            let mut forms = Vec::new();
            let mut previous = 0;
            let mut transfers = 0;
            while reader
                .pending
                .as_ref()
                .is_some_and(|(_, state)| state.prefix_move.is_some())
            {
                let frame = reader.pending.as_ref().unwrap().1.stack.last().unwrap();
                let Compound::Sequence {
                    values: Elements::Vector(values),
                    ..
                } = &frame.form
                else {
                    unreachable!()
                };
                if previous > 0 {
                    assert_eq!(values.len() - previous, 8);
                }
                assert_eq!(
                    frame.children.len(),
                    if prefix.is_empty() { values.len() } else { 0 }
                );
                previous = values.len();
                assert!(
                    reader
                        .retire_forms(&mut forms, NonZeroUsize::MIN)
                        .is_pending()
                );
                transfers += 1;
            }
            assert!(transfers > 1);
            let mut cleanup = 0;
            while reader
                .retire_forms(&mut forms, NonZeroUsize::MIN)
                .is_pending()
            {
                cleanup += 1;
            }
            assert!(cleanup >= previous);
            assert!(reader.pending.is_none() && forms.is_empty());
            assert_eq!(reader.at, at);
        }
    }

    #[test]
    fn wide_sequence_hint_can_cancel_and_honors_exact_node_limit() {
        let width = 4097;
        let text = format!("#({})", "#t ".repeat(width));
        let token = crate::Cancellation::default();
        let mut sliced =
            DatumReader::with_cancellation("stream.ss", &text, Limits::default(), token.clone())
                .unwrap();
        while sliced
            .pending
            .as_ref()
            .is_none_or(|(_, state)| state.sequence_hint.is_none())
        {
            assert!(sliced.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
        }
        token.cancel();
        assert_eq!(
            sliced.read_slice(NonZeroUsize::MIN).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        for count in [width, width + 1] {
            let limits = Limits {
                syntax_nodes: count,
                ..Limits::default()
            };
            let actual = DatumReader::new("stream.ss", &text, limits.clone())
                .unwrap()
                .read_next();
            let expected = reader(&text, limits).read_next();
            if count == width {
                assert_eq!(actual.unwrap_err().kind, ErrorKind::Resource);
                assert_eq!(expected.unwrap_err().kind, ErrorKind::Resource);
            } else {
                same_tree(&expected.unwrap().unwrap(), &actual.unwrap().unwrap());
            }
        }
    }

    #[test]
    fn one_pass_stream_matches_every_text_location_after_compaction() {
        let prefix = format!(
            ";{}\r\n#|{}#| nested |#{}|# #;({}) ",
            "中😀".repeat(1500),
            " x\r\u{85}".repeat(1600),
            " y\u{2028}".repeat(1600),
            "ignored ".repeat(600)
        );
        let mut text = prefix;
        for ending in [
            "\n", "\r", "\r\n", "\u{85}", "\r\u{85}", "\u{2028}", "\u{2029}",
        ] {
            text.push_str(&format!(
                "(a '(中 . b) #(#vu8(1 2) \"😀\")){ending}#`(a #,b #,@'(c)) "
            ));
        }
        let expected = DatumReader::new("stream.ss", &text, Limits::default())
            .unwrap()
            .read_all()
            .unwrap();
        let mut stream = reader(&text, Limits::default());
        for node in expected {
            same_tree(&stream.read_next().unwrap().unwrap(), &node);
        }
        assert!(stream.read_next().unwrap().is_none());
        assert!(stream.read_next().unwrap().is_none());
        assert!(stream.buffer.is_empty());
        assert_eq!(stream.input.takes, text.chars().count());
        assert!(stream.input.peeks < text.chars().count() * 8);
    }
    #[test]
    fn invalid_octets_defer_to_syntax_and_preserve_the_following_delimiter() {
        for (prefix, suffix, message) in [
            ("#vu8(256 ", "]", "Mismatched brackets"),
            (
                "#vu8(-1 ",
                ". 2)",
                "Dot is not allowed in a vector or bytevector",
            ),
            (
                "#vu8(1/3)",
                " 42",
                "Bytevector literal requires exact octets",
            ),
            (
                "#vu8(#t 1.0 256)",
                " 42",
                "Bytevector literal requires exact octets",
            ),
        ] {
            let text = format!("{prefix}{suffix}");
            let mut direct = DatumReader::new("stream.ss", &text, Limits::default()).unwrap();
            let a = direct.read_next().unwrap_err();
            let mut stream = reader(&text, Limits::default());
            let b = stream.read_next().unwrap_err();
            for error in [a, b] {
                assert_eq!(error.kind, ErrorKind::Reader);
                assert_eq!(error.message, message);
                assert_eq!(error.offset, Some(prefix.len()));
            }
            assert_eq!(stream.input.takes, prefix.len());
            if suffix == " 42" {
                assert_eq!(direct.read_next().unwrap().unwrap().value.write(), "42");
                assert_eq!(stream.read_next().unwrap().unwrap().value.write(), "42");
            }
        }
    }

    #[test]
    fn long_sequences_retain_only_lookahead_and_use_linear_input_work() {
        let text = "1 ".repeat(20_000);
        let mut stream = reader(&text, Limits::default());
        for index in 0..20_000 {
            let datum = stream.read_next().unwrap().unwrap();
            assert_eq!(datum.value.write(), "1");
            assert_eq!(datum.span.start_byte, index * 2);
            assert_eq!(datum.span.column, index * 2 + 1);
            assert!(stream.buffer.len() <= 6);
            assert!(stream.buffer.capacity() <= 16);
        }
        assert!(stream.read_next().unwrap().is_none());
        assert_eq!(stream.input.takes, text.len());
        assert!(stream.input.peeks <= 4 * text.len());
    }
    #[test]
    fn skipped_comments_and_whitespace_have_bounded_active_buffer() {
        for text in [
            " \r\n".repeat(20_000),
            format!(";{}\n", "a".repeat(60_000)),
            format!("#|{}|#", "中\r\n".repeat(20_000)),
        ] {
            let mut input = Input::new(&text);
            let limits = Limits::default();
            let name = crate::SourceName::from("stream.ss");
            let mut parser = Reader {
                budget: None,
                source: Cow::Owned(String::new()),
                at: 0,
                nodes: 0,
                limits: &limits,
                cancellation: None,
                located: true,
                source_text: None,
                stream: Some(StreamLocation {
                    name: &name,
                    origin: 0,
                    position: StreamPosition::default(),
                }),
                input: Some(&mut input),
            };
            parser.skip(0).unwrap();
            assert!(parser.peek().unwrap().is_none());
            assert!(parser.source.len() < 4102);
            assert!(parser.source.to_mut().capacity() < 16_384);
            assert_eq!(parser.stream.as_ref().unwrap().position.byte, text.len());
        }
    }
    #[test]
    fn compaction_preserves_cumulative_byte_and_node_limits() {
        for limits in [
            Limits {
                source_bytes: 12,
                ..Limits::default()
            },
            Limits {
                syntax_nodes: 4,
                ..Limits::default()
            },
        ] {
            let mut stream = reader("1 2 3 4 5 6 7 8 9", limits);
            let mut seen = 0;
            let error = loop {
                match stream.read_next() {
                    Ok(Some(_)) => seen += 1,
                    Err(error) => break error,
                    Ok(None) => panic!("cumulative limit was reset"),
                }
            };
            assert!(seen > 0 && seen < 9);
            assert!(matches!(
                error.kind,
                ErrorKind::Restriction | ErrorKind::Resource
            ));
            assert!(error.span.unwrap().start_byte > 0);
        }
    }
    #[test]
    fn nested_datum_comments_preserve_enclosing_dots_quotes_and_locations() {
        let source = "(#;'(#; 10 20) keep #;#;1 2 . #; 3 tail) '#;4 kept";
        let limits = Limits::default();
        let mut stream = reader(source, limits.clone());
        let mut located = DatumReader::new("stream.ss", source, limits).unwrap();
        for expected in ["(keep . tail)", "(quote kept)"] {
            let a = stream.read_next().unwrap().unwrap();
            let b = located.read_next().unwrap().unwrap();
            assert_eq!(a.value.write(), expected);
            same_tree(&a, &b);
            assert_eq!(a.children.len(), 2);
        }
        assert!(stream.read_next().unwrap().is_none());
        assert!(located.read_next().unwrap().is_none());
    }

    #[test]
    fn cancellation_inside_lookahead_leaves_the_scalar_unconsumed() {
        let mut stream = reader("\"abcdefgh\"", Limits::default());
        stream.input.cancel_peek_at = 6;
        stream.cancellation = stream.input.cancellation.clone();
        let error = stream.read_next().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(error.offset, Some(6));
        assert_eq!(stream.input.at, 6);
    }

    #[test]
    fn cancellation_and_malformed_input_keep_absolute_physical_positions() {
        let prefix = "1\r\n2\r\u{85}3\u{2028}";
        let text = format!("{prefix}bad");
        let mut stream = reader(&text, Limits::default());
        stream.input.cancel_at = prefix.len() + 2;
        stream.cancellation = stream.input.cancellation.clone();
        for value in ["1", "2", "3"] {
            assert_eq!(stream.read_next().unwrap().unwrap().value.write(), value);
        }
        let error = stream.read_next().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(
            *error.span.unwrap(),
            crate::SourceSpan::synthetic("stream.ss", prefix.len() + 2, prefix.len() + 2, 4, 3)
        );
        let text = format!("{prefix}(a]");
        let mut stream = reader(&text, Limits::default());
        for _ in 0..3 {
            stream.read_next().unwrap();
        }
        let error = stream.read_next().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Reader);
        assert_eq!(
            *error.span.unwrap(),
            crate::SourceSpan::synthetic("stream.ss", prefix.len() + 2, prefix.len() + 2, 4, 3)
        );
    }

    #[test]
    fn string_continuations_remove_exactly_one_physical_line_ending() {
        let endings = ["\n", "\r", "\r\n", "\u{85}", "\r\u{85}", "\u{2028}"];
        for first in endings {
            for second in endings {
                let text = format!("\"a\\\t \u{a0}{first} {second}b\"");
                let expected = Datum::String(String::from("a\nb"));
                let mut source = DatumReader::new("line.ss", &text, Limits::default()).unwrap();
                assert_eq!(
                    source.read_next().unwrap().unwrap().value,
                    expected,
                    "{text:?}"
                );
                let mut stream = reader(&text, Limits::default());
                assert_eq!(
                    stream.read_next().unwrap().unwrap().value,
                    expected,
                    "{text:?}"
                );
                assert!(stream.read_next().unwrap().is_none());
            }
        }
        for character in ['\u{b}', '\u{c}', '\u{2029}'] {
            let invalid = format!("\"a\\{character}\nb\"");
            assert_eq!(
                read(&invalid, &Limits::default()).unwrap_err().kind,
                ErrorKind::Reader
            );
            assert_eq!(
                reader(&invalid, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Reader
            );
            let raw = format!("\"a\\\n{character}b\"");
            let expected = Datum::String(format!("a{character}b"));
            assert_eq!(
                read(&raw, &Limits::default()).unwrap(),
                core::slice::from_ref(&expected)
            );
            assert_eq!(
                reader(&raw, Limits::default())
                    .read_next()
                    .unwrap()
                    .unwrap()
                    .value,
                expected
            );
        }
    }

    #[test]
    fn numeric_prefixes_do_not_swallow_following_hash_datums() {
        for (text, expected) in [
            ("(#t#f)", "(#t #f)"),
            ("(#e1#i2)", "(1 2.0)"),
            ("(#e#x10#i2)", "(16 2.0)"),
            ("(#t#;ignored#f)", "(#t #f)"),
        ] {
            assert_eq!(read(text, &Limits::default()).unwrap()[0].write(), expected);
            assert_eq!(
                reader(text, Limits::default())
                    .read_next()
                    .unwrap()
                    .unwrap()
                    .value
                    .write(),
                expected
            );
        }
    }

    #[test]
    fn unicode_token_limit_counts_utf16_without_repeated_scans() {
        for (character, count) in [('中', 65536), ('\u{1f600}', 32768)] {
            let text = character.to_string().repeat(count);
            let mut source = DatumReader::new("token.ss", &text, Limits::default()).unwrap();
            assert_eq!(
                source.read_next().unwrap().unwrap().value,
                Datum::Symbol(text.clone())
            );
            let mut stream = reader(&text, Limits::default());
            assert_eq!(
                stream.read_next().unwrap().unwrap().value,
                Datum::Symbol(text.clone())
            );
            let invalid = format!("{text}{character}");
            assert_eq!(
                read(&invalid, &Limits::default()).unwrap_err().kind,
                ErrorKind::Restriction
            );
            assert_eq!(
                reader(&invalid, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Restriction
            );
        }
    }

    #[test]
    fn streamed_symbols_escape_only_the_characters_that_need_it() {
        let datum = Datum::Vector(alloc::vec![
            Datum::symbol("a b\tc"),
            Datum::symbol("->x"),
            Datum::symbol("+")
        ]);
        let mut text = String::new();
        datum
            .render_to(
                false,
                &mut |c| {
                    text.push(c);
                    Ok(())
                },
                &mut || Ok(()),
            )
            .unwrap();
        assert_eq!(text, r"#(a\x20;b\x9;c ->x +)");
        assert_eq!(read(&text, &Limits::default()).unwrap(), [datum]);
    }

    #[test]
    fn character_hex_is_unsigned_ascii_and_tokens_are_bounded() {
        for text in ["#\\x+41", "#\\x+0", "#\\x-0", "#\\xg", "#\\;suffix"] {
            assert_eq!(
                read(text, &Limits::default()).unwrap_err().kind,
                ErrorKind::Reader
            );
            assert_eq!(
                reader(text, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Reader
            );
        }
        let valid = format!("#\\x{}41", "0".repeat(65520));
        assert_eq!(
            read(&valid, &Limits::default()).unwrap(),
            [Datum::Character('A')]
        );
        assert_eq!(
            reader(&valid, Limits::default())
                .read_next()
                .unwrap()
                .unwrap()
                .value,
            Datum::Character('A')
        );
        for token in [
            format!("#\\x{}41", "0".repeat(65540)),
            format!("#\\{}", "a".repeat(65540)),
        ] {
            assert_eq!(
                read(&token, &Limits::default()).unwrap_err().kind,
                ErrorKind::Restriction
            );
            assert_eq!(
                reader(&token, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Restriction
            );
        }
    }

    #[test]
    fn identifier_escape_limits_count_utf16_units() {
        for c in ['\u{ff11}', '\u{1d7ce}'] {
            let token = format!("a\\x{};", c.to_string().repeat(22000));
            assert_eq!(
                read(&token, &Limits::default()).unwrap_err().kind,
                ErrorKind::Reader
            );
            assert_eq!(
                reader(&token, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Reader
            );
        }
        let over = format!("a\\x{};", "\u{1d7ce}".repeat(33000));
        assert_eq!(
            read(&over, &Limits::default()).unwrap_err().kind,
            ErrorKind::Reader
        );
        let initial = format!("\\x{}41;", "0".repeat(65531));
        assert_eq!(
            read(&initial, &Limits::default()).unwrap(),
            [Datum::Symbol("A".into())]
        );
        let over = format!("\\x{}41;", "0".repeat(65532));
        assert_eq!(
            read(&over, &Limits::default()).unwrap_err().kind,
            ErrorKind::Restriction
        );
    }

    #[test]
    fn callback_identifier_escape_leaves_delimiter_after_invalid_digit() {
        for c in ['\u{ff21}', '\u{661}', '\u{1d7ce}'] {
            let literal = Datum::String(format!("\\x{c};Z")).write();
            let mut vm = crate::Vm::default();
            let result = vm.eval(&format!("(import (rnrs) (rnrs mutable-strings)) (let* ((s {literal}) (at 0) (p (make-custom-textual-input-port \"escape\" (lambda (b start count) (if (= at (string-length s)) 0 (begin (string-set! b start (string-ref s at)) (set! at (+ at 1)) 1))) #f #f #f))) (let ((kind (guard (c ((lexical-violation? c) (and (i/o-read-error? c) (eq? p (i/o-error-port c))))) (get-datum p) #f))) (list kind (char->integer (lookahead-char p)))))")).unwrap();
            assert_eq!(result.values, ["(#t 59)"]);
        }
    }

    #[test]
    fn final_identifier_escape_cannot_bypass_token_limit() {
        let valid = format!("{}\\x41;", "a".repeat(65530));
        assert_eq!(
            read(&valid, &Limits::default()).unwrap(),
            [Datum::Symbol(format!("{}A", "a".repeat(65530)))]
        );
        let invalid = format!("{}\\x41;", "a".repeat(65535));
        assert_eq!(
            read(&invalid, &Limits::default()).unwrap_err().kind,
            ErrorKind::Restriction
        );
        assert_eq!(
            reader(&invalid, Limits::default())
                .read_next()
                .unwrap_err()
                .kind,
            ErrorKind::Restriction
        );
    }

    #[test]
    fn lexical_regressions_keep_actual_port_conditions_through_callbacks() {
        for custom in [false, true] {
            for text in ["#\\x+41", "#\\x+0", "#\\;suffix", "\"a\\\u{b}\nb\""] {
                let literal = Datum::String(text.into()).write();
                let port = if custom {
                    format!(
                        "(let ((s {literal}) (at 0)) (make-custom-textual-input-port \"one-scalar\" (lambda (b start count) (if (or (= count 0) (= at (string-length s))) 0 (begin (string-set! b start (string-ref s at)) (set! at (+ at 1)) 1))) #f #f #f))"
                    )
                } else {
                    format!("(open-string-input-port {literal})")
                };
                let mut vm = crate::Vm::default();
                let result = vm.eval(&format!("(import (rnrs) (rnrs mutable-strings)) (let ((p {port})) (guard (c ((lexical-violation? c) (and (i/o-read-error? c) (eq? p (i/o-error-port c))))) (get-datum p) #f))")).unwrap();
                assert_eq!(result.values, ["#t"], "custom={custom}: {text:?}");
                assert_eq!(vm.eval("42").unwrap().values, ["42"]);
            }
        }
    }

    #[test]
    fn block_comment_depth_is_independent_of_surrounding_datum_depth() {
        for depth in [0, 1, 20] {
            let prefix = "(".repeat(depth);
            let suffix = ")".repeat(depth);
            let text = format!(
                "{prefix}{} ignored {}42{suffix}",
                "#|".repeat(128),
                "|#".repeat(128)
            );
            let expected = read(&format!("{prefix}42{suffix}"), &Limits::default()).unwrap();
            assert_eq!(read(&text, &Limits::default()).unwrap(), expected);
            assert_eq!(
                reader(&text, Limits::default())
                    .read_next()
                    .unwrap()
                    .unwrap()
                    .value,
                expected[0]
            );
            let invalid = format!(
                "{prefix}{} ignored {}42{suffix}",
                "#|".repeat(129),
                "|#".repeat(129)
            );
            assert_eq!(
                read(&invalid, &Limits::default()).unwrap_err().kind,
                ErrorKind::Restriction
            );
            assert_eq!(
                reader(&invalid, Limits::default())
                    .read_next()
                    .unwrap_err()
                    .kind,
                ErrorKind::Restriction
            );
        }
    }

    #[test]
    fn partial_hex_escapes_preserve_input_status_and_stream_errors() {
        for text in ["\"\\x", "\"\\x41", "\\", "\\x", "\\x41", "a\\x41"] {
            let source = read(text, &Limits::default()).unwrap_err();
            let stream = reader(text, Limits::default()).read_next().unwrap_err();
            for error in [source, stream] {
                assert_eq!(error.kind, ErrorKind::Reader, "{text:?}");
                assert!(error.incomplete, "{text:?}");
            }
            let mut vm = crate::Vm::default();
            assert_eq!(
                vm.inspect_input("partial.ss", text).unwrap(),
                InputStatus::Incomplete
            );
            assert_eq!(
                vm.inspect_input("recovery.ss", "42").unwrap(),
                InputStatus::Complete
            );
        }
        for text in [
            "\"\\xg",
            "\"\\x110000",
            "\\x\u{ff21}",
            "\\x\u{0661}",
            "\"\\xg;",
            "\"\\x;",
            "\"\\x110000;",
            "\\xg",
            "\\X",
            "\\x;",
            "\\x\u{ff21};",
            "\\x\u{0661};",
        ] {
            for error in [
                read(text, &Limits::default()).unwrap_err(),
                reader(text, Limits::default()).read_next().unwrap_err(),
            ] {
                assert_eq!(error.kind, ErrorKind::Reader, "{text:?}");
                assert!(!error.incomplete, "{text:?}");
            }
        }
    }
}

#[cfg(test)]
mod position_boundary_tests {
    use super::*;

    #[test]
    fn position_overflow_leaves_all_counters_unchanged() {
        for (mut position, scalar) in [
            (
                StreamPosition {
                    byte: usize::MAX - 1,
                    ..Default::default()
                },
                '\u{1f600}',
            ),
            (
                StreamPosition {
                    line: usize::MAX,
                    ..Default::default()
                },
                '\n',
            ),
            (
                StreamPosition {
                    column: usize::MAX,
                    ..Default::default()
                },
                'a',
            ),
            (
                StreamPosition {
                    column: usize::MAX,
                    ..Default::default()
                },
                '\r',
            ),
        ] {
            let before = position;
            let _ = position.advance(scalar);
            assert_eq!(position.byte, before.byte);
            assert_eq!(position.line, before.line);
            assert_eq!(position.column, before.column);
            assert_eq!(position.cr_column, before.cr_column);
        }
    }

    struct Input {
        remaining: Option<char>,
        consumed: usize,
    }
    impl DatumInput for Input {
        fn peek(&mut self, _: usize) -> Result<Option<char>> {
            Ok(self.remaining)
        }
        fn take(&mut self) -> Result<Option<char>> {
            self.consumed += 1;
            Ok(self.remaining.take())
        }
    }

    #[test]
    fn overflowing_stream_length_is_rejected_before_taking_input() {
        let mut reader = StreamDatumReader::new(
            "max.ss",
            Input {
                remaining: Some(' '),
                consumed: 0,
            },
            Limits {
                source_bytes: usize::MAX,
                ..Default::default()
            },
            crate::Cancellation::default(),
        )
        .unwrap();
        reader.position.byte = usize::MAX;
        let error = reader.read_next().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Restriction);
        assert_eq!(reader.position.byte, usize::MAX);
        assert_eq!(reader.input.consumed, 0);
        assert!(reader.buffer.is_empty());
    }

    #[test]
    fn overflowing_scalar_column_does_not_consume_external_input() {
        let mut reader = StreamDatumReader::new(
            "column.ss",
            Input {
                remaining: Some(' '),
                consumed: 0,
            },
            Limits::default(),
            crate::Cancellation::default(),
        )
        .unwrap();
        reader.position.column = usize::MAX;
        let error = reader.read_next().unwrap_err();
        assert_eq!(error.kind, ErrorKind::Restriction);
        assert_eq!(reader.position.byte, 0);
        assert_eq!(reader.position.column, usize::MAX);
        assert_eq!(reader.input.consumed, 0);
    }
}

#[cfg(test)]
mod comment_cleanup_tests {
    use super::*;

    fn discarded_items(reader: &DatumReader) -> Option<usize> {
        match reader.pending.as_ref()?.1.discarded.as_ref()? {
            Datum::Vector(items) => Some(items.len()),
            _ => None,
        }
    }

    #[test]
    fn sliced_comments_release_children_before_resuming_at_the_next_token() {
        let vector = format!("#({})", "#t ".repeat(1024));
        for (source, expected) in [
            (format!("#;{vector} 42"), "42"),
            (format!("(alpha #;{vector} . omega)"), "(alpha . omega)"),
            (format!("#;#;{vector} ignore (a)"), "(a)"),
        ] {
            let mut reader = DatumReader::new("comment.ss", &source, Limits::default()).unwrap();
            while discarded_items(&reader).is_none() {
                assert!(reader.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
            }
            assert_eq!(discarded_items(&reader), Some(1024));
            let after_token = reader.at;
            let budget = NonZeroUsize::new(7).unwrap();
            for i in 1..=140 {
                assert!(reader.read_slice(budget).unwrap().is_pending());
                assert_eq!(discarded_items(&reader), Some(1024 - 7 * i));
                assert_eq!(reader.at, after_token);
            }
            assert_eq!(reader.read_next().unwrap().unwrap().value.write(), expected);
            assert!(reader.read_next().unwrap().is_none());
        }
    }

    #[test]
    fn cancelled_comment_cleanup_can_be_drained_with_the_original_budget() {
        let source = format!("(#;#({}) never-read)", "#t ".repeat(1024));
        let token = crate::Cancellation::default();
        let mut reader =
            DatumReader::with_cancellation("comment.ss", &source, Limits::default(), token.clone())
                .unwrap();
        while discarded_items(&reader).is_none() {
            assert!(reader.read_with_budget(&mut 1, true).unwrap().is_pending());
        }
        token.cancel();
        assert_eq!(
            reader.read_with_budget(&mut 1, true).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        let mut forms = Vec::new();
        for n in 1..=1024 {
            assert!(
                reader
                    .retire_forms(&mut forms, NonZeroUsize::MIN)
                    .is_pending()
            );
            assert_eq!(discarded_items(&reader), Some(1024 - n));
        }
        while reader
            .retire_forms(&mut forms, NonZeroUsize::MIN)
            .is_pending()
        {}
        assert!(reader.pending.is_none() && forms.is_empty());
    }
}
