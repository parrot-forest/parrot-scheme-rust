use alloc::{format, string::String, sync::Arc, vec::Vec};
use core::fmt;
use sha2::{Digest, Sha256};

/// 名称与原始 UTF-8 内容共同确定版本；CRLF 和注释均参与摘要。
#[derive(Clone)]
pub struct SourceIdentity {
    pub name: crate::SourceName,
    pub sha256: String,
    pub utf8_bytes: usize,
    content: SourceContent,
}

/// 可克隆的源码修订引用。各个位置共享同一份名称、原文和摘要。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceRevision(triomphe::Arc<SourceIdentity>);

impl SourceRevision {
    /// 建立共享修订。内存不足时返回资源条件。
    pub fn try_new(identity: SourceIdentity) -> crate::Result<Self> {
        triomphe::Arc::try_new(identity)
            .map(Self)
            .map_err(|_| crate::Error::allocation_failed("Cannot retain source identity"))
    }

    /// 当前仍持有此修订的强引用数。并发克隆和释放可以改变此读数。
    pub fn strong_count(&self) -> usize {
        triomphe::Arc::strong_count(&self.0)
    }

    /// 判断是否引用同一次读入创建的修订对象。
    pub fn ptr_eq(left: &Self, right: &Self) -> bool {
        triomphe::Arc::ptr_eq(&left.0, &right.0)
    }
}

impl core::ops::Deref for SourceRevision {
    type Target = SourceIdentity;

    fn deref(&self) -> &SourceIdentity {
        &self.0
    }
}

impl AsRef<SourceIdentity> for SourceRevision {
    fn as_ref(&self) -> &SourceIdentity {
        self
    }
}

impl fmt::Display for SourceRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_ref(), f)
    }
}

#[derive(Clone)]
enum SourceContent {
    Shared(Arc<str>),
    Owned(triomphe::Arc<String>),
}
impl SourceContent {
    fn try_owned(text: String) -> crate::Result<Self> {
        triomphe::Arc::try_new(text)
            .map(Self::Owned)
            .map_err(|_| crate::Error::allocation_failed("Cannot retain source text"))
    }
}
impl core::ops::Deref for SourceContent {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Shared(text) => text,
            Self::Owned(text) => text,
        }
    }
}
impl PartialEq for SourceIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.sha256 == other.sha256
    }
}
impl Eq for SourceIdentity {}
impl core::hash::Hash for SourceIdentity {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::hash::Hash::hash(&self.name, state);
        core::hash::Hash::hash(&self.sha256, state);
    }
}
impl fmt::Debug for SourceIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceIdentity")
            .field("name", &self.name)
            .field("sha256", &self.sha256)
            .field("utf8_bytes", &self.utf8_bytes)
            .finish()
    }
}
impl SourceIdentity {
    pub fn text(name: impl Into<String>, text: &str) -> Self {
        let name: String = name.into();
        Self::from_digest(
            name.into(),
            SourceContent::Shared(Arc::from(text)),
            format!("{:x}", Sha256::digest(text.as_bytes())),
        )
    }
    fn from_digest(name: crate::SourceName, text: SourceContent, sha256: String) -> Self {
        Self {
            name,
            sha256,
            utf8_bytes: text.len(),
            content: text,
        }
    }
    fn try_from_hash(name: String, text: SourceContent, digest: &[u8; 32]) -> crate::Result<Self> {
        let name = crate::SourceName::try_from_owned(name)
            .ok_or_else(|| crate::Error::allocation_failed("Cannot retain source name"))?;
        Ok(Self::from_digest(name, text, Self::digest_text(digest)?))
    }
    /// 只计算精确 UTF-8 原文的 SHA-256，不复制或持有原文。存储失败返回资源错误。
    pub fn try_text_digest(text: &str) -> crate::Result<String> {
        Self::digest_text(&Sha256::digest(text.as_bytes()).into())
    }
    fn digest_text(digest: &[u8; 32]) -> crate::Result<String> {
        let mut hex = String::new();
        hex.try_reserve_exact(64)
            .map_err(|_| crate::Error::allocation_failed("Cannot allocate source digest"))?;
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        for &byte in digest {
            hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
            hex.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
        Ok(hex)
    }
    pub fn from_utf16(name: impl Into<String>, units: &[u16]) -> crate::Result<Self> {
        let name = name.into();
        let text = decode_source_utf16(&name, units, usize::MAX, None)?;
        let hash = Sha256::digest(text.as_bytes());
        Self::try_from_hash(name, SourceContent::try_owned(text)?, &hash.into())
    }
    pub fn content(&self) -> &str {
        &self.content
    }
    pub fn slice(&self, span: &SourceSpan) -> crate::Result<&str> {
        if span.source.as_deref() != Some(self) {
            return Err(crate::Error::try_message(
                crate::ErrorKind::Range,
                "Span belongs to another source revision",
            ));
        }
        self.content
            .get(span.start_byte..span.end_byte)
            .ok_or_else(|| {
                crate::Error::try_message(
                    crate::ErrorKind::Range,
                    "Source range is invalid or splits a Unicode scalar",
                )
            })
    }
    pub fn line(&self, number: usize) -> crate::Result<Option<&str>> {
        if number == 0 {
            return Err(crate::Error::try_message(
                crate::ErrorKind::Range,
                "Source line must be positive",
            ));
        }
        let mut row = 1;
        let mut start = 0;
        let mut chars = self.content.char_indices().peekable();
        while let Some((offset, character)) = chars.next() {
            if matches!(character, '\r' | '\n' | '\u{85}' | '\u{2028}') {
                if row == number {
                    return Ok(Some(&self.content[start..offset]));
                }
                start = offset + character.len_utf8();
                if character == '\r' {
                    if let Some(&(next, '\n' | '\u{85}')) = chars.peek() {
                        let (_, second) = chars.next().unwrap();
                        start = next + second.len_utf8();
                    }
                }
                row += 1;
            }
        }
        Ok((row == number).then(|| &self.content[start..]))
    }
}
impl fmt::Display for SourceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}@{} ({} bytes)",
            self.name, self.sha256, self.utf8_bytes
        )
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct SourceSpan {
    pub name: crate::SourceName,
    pub source: Option<SourceRevision>,
    pub start_byte: usize,
    pub end_byte: usize,
    pub line: usize,
    pub column: usize,
    /// 宏展开前的位置链。使用可失败共享引用，避免诊断路径绕过资源错误协议。
    pub origin: Option<triomphe::Arc<SourceSpan>>,
    /// 宏展开事件的共享句柄。使用可失败 `triomphe::Arc`，以便来源链发布遵守
    /// 资源错误合同；旧版的 `alloc::sync::Arc` 会在内存拒绝时直接中止。
    pub expansion: Option<triomphe::Arc<SourceExpansion>>,
}
impl fmt::Debug for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceSpan")
            .field("name", &self.name)
            .field("source", &self.source)
            .field("start_byte", &self.start_byte)
            .field("end_byte", &self.end_byte)
            .field("line", &self.line)
            .field("column", &self.column)
            .field(
                "expansion",
                &self.expansion.as_ref().map(|event| &event.keyword),
            )
            .finish()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceExpansion {
    pub keyword: String,
    pub invocation: SourceSpan,
    pub definition: SourceSpan,
}
#[derive(Clone, Debug)]
pub struct ExpansionTrace {
    events: Vec<triomphe::Arc<SourceExpansion>>,
}
impl ExpansionTrace {
    pub fn events(&self) -> &[triomphe::Arc<SourceExpansion>] {
        &self.events
    }
    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}
fn trace_allocation() -> crate::Error {
    crate::Error::allocation_failed("Expansion trace workspace allocation failed")
}

fn visit_trace_node<T>(visited: &mut hashbrown::HashTable<usize>, node: &T) -> crate::Result<bool> {
    fn hash(address: &usize) -> u64 {
        (*address as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }

    let address = core::ptr::from_ref(node) as usize;
    let key = hash(&address);
    if visited.find(key, |entry| *entry == address).is_some() {
        return Ok(false);
    }
    visited
        .try_reserve(1, hash)
        .map_err(|_| trace_allocation())?;
    visited.insert_unique(key, address, hash);
    Ok(true)
}

pub fn expansion_trace(span: &SourceSpan, limit: usize) -> crate::Result<ExpansionTrace> {
    if !(1..=4096).contains(&limit) {
        return Err(crate::Error::try_message(
            crate::ErrorKind::Range,
            "Expansion trace limit must be between 1 and 4096",
        ));
    }
    let mut events = Vec::new();
    if span.expansion.is_none() && span.origin.is_none() {
        return Ok(ExpansionTrace { events });
    }
    // 所有位置与事件都由输入持有，遍历期间地址稳定；结果只保留实际输出的事件。
    let mut seen_positions = hashbrown::HashTable::new();
    let mut seen_events = hashbrown::HashTable::new();
    let mut pending = Vec::new();
    pending.try_reserve(1).map_err(|_| trace_allocation())?;
    pending.push(span);
    while let Some(position) = pending.pop() {
        if !visit_trace_node(&mut seen_positions, position)? {
            continue;
        }
        if let Some(origin) = position.origin.as_deref() {
            pending.try_reserve(1).map_err(|_| trace_allocation())?;
            pending.push(origin);
        }
        if let Some(event) = &position.expansion {
            if visit_trace_node(&mut seen_events, event.as_ref())? {
                events.try_reserve(1).map_err(|_| trace_allocation())?;
                events.push(event.clone());
                if events.len() == limit {
                    break;
                }
                pending.try_reserve(2).map_err(|_| trace_allocation())?;
                pending.push(&event.definition);
                pending.push(&event.invocation);
            }
        }
    }
    Ok(ExpansionTrace { events })
}
impl SourceSpan {
    pub(crate) fn expanded(&self, event: triomphe::Arc<SourceExpansion>) -> crate::Result<Self> {
        let origin = triomphe::Arc::try_new(self.clone())
            .map_err(|_| crate::Error::allocation_failed("Cannot retain source origin"))?;
        Ok(Self {
            origin: Some(origin),
            expansion: Some(event),
            ..self.clone()
        })
    }
    pub fn text(&self) -> crate::Result<Option<&str>> {
        self.source
            .as_ref()
            .map(|source| source.slice(self))
            .transpose()
    }
    pub fn synthetic(
        name: impl Into<String>,
        start_byte: usize,
        end_byte: usize,
        line: usize,
        column: usize,
    ) -> Self {
        let name: String = name.into();
        Self::synthetic_shared(name.into(), start_byte, end_byte, line, column)
    }
    /// 使用静态名称构造位置；创建和克隆均不申请堆空间。
    pub fn synthetic_static(
        name: &'static str,
        start_byte: usize,
        end_byte: usize,
        line: usize,
        column: usize,
    ) -> Self {
        Self::synthetic_shared(
            crate::SourceName::from_static(name),
            start_byte,
            end_byte,
            line,
            column,
        )
    }
    pub(crate) fn synthetic_shared(
        name: crate::SourceName,
        start_byte: usize,
        end_byte: usize,
        line: usize,
        column: usize,
    ) -> Self {
        Self {
            name,
            source: None,
            origin: None,
            expansion: None,
            start_byte,
            end_byte,
            line,
            column,
        }
    }
}
impl fmt::Display for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.name, self.line, self.column)
    }
}
#[derive(Clone)]
pub struct SourceText {
    identity: SourceRevision,
    index: triomphe::Arc<Vec<PositionBlock>>,
}

const BLOCK_BYTES: usize = u64::BITS as usize;

// Each chunk ends at a UTF-8 scalar boundary. A CR and its LF or NEL may span two chunks.
const SCAN_BYTES: usize = 4096;
pub(crate) fn scan_chunks(mut text: &str) -> impl Iterator<Item = &str> {
    core::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut end = SCAN_BYTES.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let (chunk, rest) = text.split_at(end);
        text = rest;
        Some(chunk)
    })
}

pub(crate) fn utf16_length(text: &str, token: &crate::Cancellation) -> crate::Result<usize> {
    let mut units = 0;
    for chunk in scan_chunks(text) {
        token.check()?;
        units += chunk.encode_utf16().count();
    }
    Ok(units)
}

// 调用方已验证整个前缀。错误定位也按窗口解码，使长前缀能在扫描期间响应取消。
fn validated_prefix_chars(mut bytes: &[u8]) -> impl Iterator<Item = char> + '_ {
    core::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let mut end = bytes.len().min(SCAN_BYTES);
        while end < bytes.len() && bytes[end] & 0xc0 == 0x80 {
            end -= 1;
        }
        let (chunk, rest) = bytes.split_at(end);
        bytes = rest;
        Some(core::str::from_utf8(chunk).expect("validated UTF-8 prefix"))
    })
    .flat_map(str::chars)
}

#[derive(Clone, Copy)]
struct PositionBlock {
    line: usize,
    column: usize,
    scalar_ends: u64,
    line_ends: u64,
}

impl PositionBlock {
    fn new(line: usize, column: usize) -> Self {
        Self {
            line,
            column,
            scalar_ends: 0,
            line_ends: 0,
        }
    }

    // 位 i 表示第 i 个字节结束一个标量或一个完整的 Scheme 行终止符。
    fn position(&self, bytes: usize) -> (usize, usize) {
        let prefix = if bytes == BLOCK_BYTES {
            u64::MAX
        } else {
            (1u64 << bytes) - 1
        };
        let lines = self.line_ends & prefix;
        let scalars = self.scalar_ends & prefix;
        if lines == 0 {
            (self.line, self.column + scalars.count_ones() as usize)
        } else {
            let through_last_newline = u64::MAX >> lines.leading_zeros();
            (
                self.line + lines.count_ones() as usize,
                1 + (scalars & !through_last_newline).count_ones() as usize,
            )
        }
    }
}

pub(crate) fn decode_source_utf16(
    name: &str,
    units: &[u16],
    limit: usize,
    token: Option<&crate::Cancellation>,
) -> crate::Result<String> {
    let mut text = String::new();
    if let Some(token) = token {
        SourceText::check_input(name, token)?;
    }
    for (i, scalar) in char::decode_utf16(units.iter().copied()).enumerate() {
        if i % 256 == 0 {
            if let Some(token) = token {
                SourceText::check_input(name, token)?;
            }
        }
        let ch = scalar.map_err(|_| {
            crate::reader::preflight_error(
                name,
                text.chars(),
                token,
                crate::Error::try_message(
                    crate::ErrorKind::Reader,
                    "Source contains an unpaired Unicode surrogate",
                ),
            )
        })?;
        if ch.len_utf8() > limit - text.len() {
            return Err(crate::reader::preflight_error(
                name,
                text.chars(),
                token,
                crate::Error::try_message(
                    crate::ErrorKind::Restriction,
                    "Source exceeds byte limit",
                ),
            ));
        }
        text.try_reserve(ch.len_utf8())
            .map_err(|_| crate::Error::allocation_failed("Cannot allocate source text"))?;
        text.push(ch);
    }
    Ok(text)
}

impl SourceText {
    pub fn new(name: impl Into<String>, text: impl Into<Arc<str>>) -> Self {
        Self::build(name.into(), SourceContent::Shared(text.into()), None)
            .expect("uninterruptible source index")
    }
    pub(crate) fn with_cancellation(
        name: String,
        text: &str,
        token: &crate::Cancellation,
    ) -> crate::Result<Self> {
        Self::check_input(&name, token)?;
        let mut owned = Self::source_buffer(text.len())?;
        for chunk in scan_chunks(text) {
            Self::check_input(&name, token)?;
            owned.push_str(chunk);
        }
        Self::from_owned_text(name, owned, token)
    }
    pub(crate) fn from_owned_text(
        name: String,
        text: String,
        token: &crate::Cancellation,
    ) -> crate::Result<Self> {
        Self::build(name, SourceContent::try_owned(text)?, Some(token))
    }
    pub(crate) fn from_utf8(
        name: String,
        bytes: &[u8],
        limit: usize,
        token: &crate::Cancellation,
    ) -> crate::Result<Self> {
        Self::check_input(&name, token)?;
        // Validate oversized input too: malformed UTF-8 has a diagnostic byte offset.
        let mut owned = if bytes.len() <= limit {
            Some(Self::source_buffer(bytes.len())?)
        } else {
            None
        };
        let mut offset = 0;
        while offset < bytes.len() {
            Self::check_input(&name, token)?;
            let rest = &bytes[offset..];
            let window = &rest[..rest.len().min(SCAN_BYTES)];
            let chunk = match core::str::from_utf8(window) {
                Ok(chunk) => chunk,
                Err(error) if error.error_len().is_none() && window.len() < rest.len() => {
                    // Retry the trailing partial scalar at the start of the next window.
                    core::str::from_utf8(&window[..error.valid_up_to()]).expect("validated prefix")
                }
                Err(error) => {
                    let invalid = offset + error.valid_up_to();
                    return Err(crate::reader::preflight_error(
                        &name,
                        validated_prefix_chars(&bytes[..invalid]),
                        Some(token),
                        crate::Error::try_message(crate::ErrorKind::Reader, "Invalid UTF-8 source"),
                    ));
                }
            };
            if let Some(text) = &mut owned {
                text.push_str(chunk);
            }
            offset += chunk.len();
        }
        Self::check_input(&name, token)?;
        if let Some(text) = owned {
            return Self::from_owned_text(name, text, token);
        }
        // Byte input validates encoding first, including invalid sequences beyond the source limit.
        let mut end = limit;
        while end > 0 && bytes[end] & 0xc0 == 0x80 {
            end -= 1;
        }
        Err(crate::reader::preflight_error(
            &name,
            validated_prefix_chars(&bytes[..end]),
            Some(token),
            crate::Error::try_message(crate::ErrorKind::Restriction, "Source exceeds byte limit"),
        ))
    }
    fn check_input(name: &str, token: &crate::Cancellation) -> crate::Result<()> {
        token.check().map_err(|e| e.at_source_start(name))
    }
    fn source_buffer(bytes: usize) -> crate::Result<String> {
        let mut text = String::new();
        text.try_reserve_exact(bytes).map_err(|_| {
            crate::Error::try_message(crate::ErrorKind::Restriction, "Cannot allocate source text")
        })?;
        Ok(text)
    }
    fn build(
        name: String,
        text: SourceContent,
        token: Option<&crate::Cancellation>,
    ) -> crate::Result<Self> {
        let mut hash = Sha256::new();
        let mut index = Vec::new();
        index
            .try_reserve_exact(text.len().div_ceil(BLOCK_BYTES))
            .map_err(|_| {
                crate::Error::try_message(
                    crate::ErrorKind::Restriction,
                    "Cannot allocate source position index",
                )
            })?;
        let mut block = PositionBlock::new(1, 1);
        let mut block_start = 0;
        let mut end = 0;
        for chunk in scan_chunks(&text) {
            if let Some(token) = token {
                Self::check_input(&name, token)?;
            }
            hash.update(chunk.as_bytes());
            for c in chunk.chars() {
                end += c.len_utf8();
                let last = end - 1;
                if last - block_start >= BLOCK_BYTES {
                    let (line, column) = block.position(BLOCK_BYTES);
                    index.push(block);
                    block = PositionBlock::new(line, column);
                    block_start += BLOCK_BYTES;
                }
                let flag = 1u64 << (last - block_start);
                block.scalar_ends |= flag;
                let newline = match c {
                    '\r' => !text[end..].starts_with(['\n', '\u{85}']),
                    '\n' | '\u{85}' | '\u{2028}' => true,
                    _ => false,
                };
                if newline {
                    block.line_ends |= flag;
                }
            }
        }
        if !text.is_empty() {
            index.push(block);
        }
        Ok(Self {
            identity: SourceRevision::try_new(SourceIdentity::try_from_hash(
                name,
                text,
                &hash.finalize().into(),
            )?)?,
            index: triomphe::Arc::try_new(index)
                .map_err(|_| crate::Error::allocation_failed("Cannot retain source index"))?,
        })
    }
    pub fn identity(&self) -> &SourceRevision {
        &self.identity
    }
    pub fn text(&self) -> &str {
        self.identity.content()
    }
    fn position(&self, start: usize) -> (usize, usize) {
        if start == 0 {
            return (1, 1);
        }
        let block = (start - 1) / BLOCK_BYTES;
        self.index[block].position(start - block * BLOCK_BYTES)
    }
    pub fn span(&self, start: usize, end: usize) -> SourceSpan {
        let text = self.text();
        let mut start = start.min(text.len());
        let mut end = end.min(text.len());
        while !text.is_char_boundary(start) {
            start -= 1;
        }
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let (line, column) = self.position(start);
        SourceSpan {
            name: self.identity.name.clone(),
            source: Some(self.identity.clone()),
            origin: None,
            expansion: None,
            start_byte: start,
            end_byte: end.max(start),
            line,
            column,
        }
    }
}

#[cfg(test)]
mod source_position_index_tests {
    use super::*;

    #[test]
    fn byte_reader_error_positions_cross_unicode_and_line_boundaries() {
        let mut input = "x".repeat(SCAN_BYTES - 1);
        input.push_str("\r\u{85}");
        input.push_str(&"😀".repeat(SCAN_BYTES / 4));
        input.push_str("\u{2028}é");
        let end = input.len();
        let limits = crate::Limits {
            source_bytes: end - 1,
            ..Default::default()
        };
        let error = crate::DatumReader::from_utf8("cross.ss", input.as_bytes(), limits.clone())
            .err()
            .unwrap();
        assert_eq!(error.kind, crate::ErrorKind::Restriction);
        let span = error.span.unwrap();
        assert_eq!((span.start_byte, span.line, span.column), (end - 2, 3, 1));

        let mut invalid = input.into_bytes();
        invalid.push(0xff);
        let error = crate::DatumReader::from_utf8("cross.ss", &invalid, limits)
            .err()
            .unwrap();
        assert_eq!(error.kind, crate::ErrorKind::Reader);
        let span = error.span.unwrap();
        assert_eq!((span.start_byte, span.line, span.column), (end, 3, 2));
    }

    #[test]
    fn byte_reader_observes_cancel_while_locating_a_late_error() {
        let size = 64 * SCAN_BYTES;
        for invalid in [false, true] {
            let mut bytes = alloc::vec![b'a'; size];
            if invalid {
                bytes.push(0xff);
            }
            let limits = crate::Limits {
                source_bytes: size - 1,
                ..Default::default()
            };
            // 前 64 个窗口已通过编码检查。取消发生在回放诊断位置期间。
            let token = crate::Cancellation::after_polls(128).0;
            let error =
                crate::DatumReader::from_utf8_with_cancellation("late.ss", &bytes, limits, token)
                    .err()
                    .unwrap();
            assert_eq!(error.kind, crate::ErrorKind::Cancelled);
            let span = error.span.unwrap();
            assert_eq!((span.start_byte, span.line, span.column), (0, 1, 1));
        }
    }

    #[test]
    fn byte_reader_observes_cancel_before_later_invalid_input() {
        let mut bytes = alloc::vec![b' '; 5 * SCAN_BYTES];
        bytes.push(0xff);
        for limit in [8, bytes.len()] {
            let token = crate::Cancellation::after_polls(3).0;
            let limits = crate::Limits {
                source_bytes: limit,
                ..Default::default()
            };
            let error =
                crate::DatumReader::from_utf8_with_cancellation("bytes.ss", &bytes, limits, token)
                    .err()
                    .unwrap();
            assert_eq!(error.kind, crate::ErrorKind::Cancelled);
            assert_eq!(error.span.unwrap().name, "bytes.ss");
        }
    }

    #[test]
    fn long_source_index_construction_observes_cancellation() {
        let token = crate::Cancellation::after_polls(3).0;
        let text = "界😀\r\n".repeat(8192);
        let result = SourceText::build(
            "index.ss".into(),
            SourceContent::Shared(Arc::from(text)),
            Some(&token),
        );
        let error = result
            .err()
            .expect("source indexing completed after cancellation");
        assert_eq!(error.kind, crate::ErrorKind::Cancelled);
        assert_eq!(error.span.unwrap().name, "index.ss");
    }

    #[test]
    fn byte_reader_preserves_utf8_and_reports_absolute_invalid_offsets() {
        for prefix in SCAN_BYTES - 3..=SCAN_BYTES {
            for scalar in ['é', '界', '😀'] {
                let mut input = " ".repeat(prefix);
                input.push(scalar);
                let valid = input.as_bytes();
                let reader =
                    crate::DatumReader::from_utf8("cross.ss", valid, crate::Limits::default())
                        .unwrap();
                assert_eq!(reader.source().text(), input);
                assert_eq!(
                    reader.source().identity().sha256,
                    format!("{:x}", Sha256::digest(valid))
                );
                let span = reader.source().span(valid.len(), valid.len());
                assert_eq!(span.column, prefix + 2);
                for split in 1..scalar.len_utf8() {
                    let truncated = &valid[..prefix + split];
                    for suffix in [&[][..], &b"x"[..], &[0xff][..]] {
                        let broken = [truncated, suffix].concat();
                        for limit in [8, broken.len()] {
                            let limits = crate::Limits {
                                source_bytes: limit,
                                ..Default::default()
                            };
                            let error = crate::DatumReader::from_utf8("cross.ss", &broken, limits)
                                .err()
                                .unwrap();
                            assert_eq!(error.kind, crate::ErrorKind::Reader);
                            let span = error.span.unwrap();
                            assert_eq!((span.start_byte, span.end_byte), (prefix, prefix));
                        }
                    }
                }
                let limits = crate::Limits {
                    source_bytes: prefix,
                    ..Default::default()
                };
                assert_eq!(
                    crate::DatumReader::from_utf8("cross.ss", valid, limits)
                        .err()
                        .unwrap()
                        .kind,
                    crate::ErrorKind::Restriction
                );
            }
        }
    }

    #[test]
    fn borrowed_source_copy_checks_cancellation_and_shared_input_keeps_its_storage() {
        let token = crate::Cancellation::after_polls(3).0;
        let input: Arc<str> = Arc::from("a".repeat(5 * SCAN_BYTES));
        let error = SourceText::with_cancellation("copy.ss".into(), &input, &token)
            .err()
            .unwrap();
        assert_eq!(error.kind, crate::ErrorKind::Cancelled);
        assert_eq!(error.span.unwrap().name, "copy.ss");
        let source = SourceText::new("shared.ss", input.clone());
        assert_eq!(source.text().as_ptr(), input.as_ptr());
    }

    #[test]
    fn chunk_boundaries_preserve_multibyte_scalars_digest_and_physical_lines() {
        for newline in ["\n", "\u{85}"] {
            let mut text = "x".repeat(SCAN_BYTES - 1);
            text.push('\r');
            text.push_str(newline);
            text.push_str(&"a".repeat(SCAN_BYTES - newline.len() - 1));
            text.push('😀');
            let reader =
                crate::DatumReader::new("chunks.ss", &text, crate::Limits::default()).unwrap();
            let source = reader.source();
            assert_eq!(
                source.identity().sha256,
                format!("{:x}", Sha256::digest(text.as_bytes()))
            );
            let second_line = SCAN_BYTES + newline.len();
            let span = source.span(second_line, second_line);
            assert_eq!((span.line, span.column), (2, 1));
            let end = source.span(text.len(), text.len());
            assert_eq!((end.line, end.column), (2, SCAN_BYTES - newline.len() + 1));
            assert!(scan_chunks(&text).all(|chunk| !chunk.is_empty() && chunk.len() <= SCAN_BYTES));
        }
    }

    #[test]
    fn long_source_cancelled_during_admission_leaves_budget_uncharged() {
        let text = ";界😀\n".repeat(8192);
        let mut vm = crate::Vm::default();
        vm.set_cancellation(crate::Cancellation::after_polls(3).0)
            .unwrap();
        let error = vm.start_named("admission.ss", &text).unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Cancelled);
        assert_eq!(error.span.unwrap().name, "admission.ss");
        assert_eq!(vm.resources().source_bytes, 0);
        assert!(!vm.is_running());
        vm.set_cancellation(crate::Cancellation::default()).unwrap();
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn sparse_columns_match_scalar_positions_and_bound_every_scan() {
        let mut input = String::new();
        let mut starts = alloc::vec![0];
        for separator in ["\r\n", "\r\u{85}", "\u{2028}", "\n", "\r", "\u{85}"] {
            input.push_str(&"a界🦀".repeat(128));
            input.push_str(separator);
            starts.push(input.len());
        }
        input.push_str("结尾");
        let source = SourceText::new("mixed.ss", input.as_str());
        for byte in 0..=input.len() {
            let mut start = byte;
            while !input.is_char_boundary(start) {
                start -= 1;
            }
            let line = starts.partition_point(|&offset| offset <= start) - 1;
            let span = source.span(byte, byte);
            assert_eq!((span.start_byte, span.end_byte), (start, start));
            assert_eq!(
                (span.line, span.column),
                (line + 1, 1 + input[starts[line]..start].chars().count())
            );
        }
    }

    #[test]
    fn dense_short_lines_bound_the_index_by_bytes() {
        let source = SourceText::new("short.ss", "hi\n".repeat(2000));
        assert_eq!(source.index.len(), 6000usize.div_ceil(BLOCK_BYTES));
        let end = source.span(6000, 6000);
        assert_eq!((end.line, end.column), (2001, 1));
    }
}
