use alloc::string::{String, ToString};
use alloc::{boxed::Box, sync::Arc};
use core::fmt;
use core::ops::Deref;

type HostError = dyn core::error::Error + Send + Sync + 'static;

/// 可克隆的宿主错误原因。克隆保留同一对象，可以直接检查其具体类型。
#[derive(Clone, Debug)]
pub struct ErrorCause(triomphe::Arc<CauseStorage>);

#[derive(Debug)]
enum CauseStorage {
    Shared(Arc<HostError>),
    Driver(Box<HostError>),
    #[cfg(feature = "std")]
    Panic(crate::FatalPanic),
}

impl ErrorCause {
    /// 尝试接收宿主已经共享的错误，保留该对象的身份。
    ///
    /// 保存共享原因仍需要为运行时自己的句柄分配一块存储。分配器拒绝时
    /// 返回 `None`，调用方应保留主错误类别和消息并释放传入的共享载荷。
    pub fn from_shared(cause: Arc<HostError>) -> Option<Self> {
        Self::try_from_shared(cause)
    }

    /// `from_shared` 的显式可失败别名。
    pub fn try_from_shared(cause: Arc<HostError>) -> Option<Self> {
        triomphe::Arc::try_new(CauseStorage::Shared(cause))
            .ok()
            .map(Self)
    }

    /// 比较共享对象的身份，包括载荷大小为零的错误。
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        if let (CauseStorage::Shared(x), CauseStorage::Shared(y)) = (&*a.0, &*b.0) {
            Arc::ptr_eq(x, y)
        } else {
            triomphe::Arc::ptr_eq(&a.0, &b.0)
        }
    }
}

impl Deref for ErrorCause {
    type Target = HostError;
    fn deref(&self) -> &Self::Target {
        match &*self.0 {
            CauseStorage::Shared(value) => value.as_ref(),
            CauseStorage::Driver(value) => value.as_ref(),
            #[cfg(feature = "std")]
            CauseStorage::Panic(value) => value,
        }
    }
}

impl AsRef<HostError> for ErrorCause {
    fn as_ref(&self) -> &HostError {
        self.deref()
    }
}

impl fmt::Display for ErrorCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Reader,
    Compile,
    Verify,
    Syntax,
    Library,
    Unbound,
    Uninitialized,
    Arity,
    Type,
    Assertion,
    Range,
    Numeric,
    Values,
    Uncaught,
    Resource,
    Restriction,
    Cancelled,
    Interrupted,
    Unsupported,
    State,
    Io,
    Host,
    HostContract,
    HostPermission,
    HostBudget,
    HostThread,
    HostTimeout,
    Fatal,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Reader => "reader",
            Self::Compile => "compile",
            Self::Verify => "verify",
            Self::Syntax => "syntax",
            Self::Library => "library",
            Self::Unbound => "unbound",
            Self::Uninitialized => "uninitialized",
            Self::Arity => "arity",
            Self::Type => "type",
            Self::Assertion => "assertion",
            Self::Range => "range",
            Self::Numeric => "numeric",
            Self::Values => "values",
            Self::Uncaught => "uncaught",
            Self::Resource => "resource",
            Self::Restriction => "restriction",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Unsupported => "unsupported",
            Self::State => "state",
            Self::Io => "i/o",
            Self::Host => "host",
            Self::HostContract => "host-contract",
            Self::HostPermission => "host-permission",
            Self::HostBudget => "host-budget",
            Self::HostThread => "host-thread",
            Self::HostTimeout => "host-timeout",
            Self::Fatal => "fatal",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    pub offset: Option<usize>,
    pub span: Option<alloc::boxed::Box<crate::SourceSpan>>,
    pub incomplete: bool,
    pub(crate) diagnostic_allocation_failed: bool,
    suppressed_truncated: bool,
    /// 未处理的显式 Scheme 异常，能跨宿主数据边界时保存其数据快照。
    pub raised: Option<alloc::boxed::Box<crate::Datum>>,
    pub condition: Option<alloc::boxed::Box<crate::Root>>,
    pub cause: Option<ErrorCause>,
    pub suppressed: alloc::vec::Vec<Error>,
    pub(crate) calls: Option<alloc::boxed::Box<crate::CallTrace>>,
}
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.message == other.message
            && self.offset == other.offset
            && self.span == other.span
            && self.incomplete == other.incomplete
            && self.raised == other.raised
            && self.condition == other.condition
            && self.suppressed == other.suppressed
            && self.suppressed_truncated == other.suppressed_truncated
            && self.calls == other.calls
            && match (&self.cause, &other.cause) {
                (None, None) => true,
                (Some(a), Some(b)) => ErrorCause::ptr_eq(a, b),
                _ => false,
            }
    }
}

impl Error {
    pub(crate) fn set_owned_cause(
        &mut self,
        cause: impl core::error::Error + Send + Sync + 'static,
    ) {
        use fallible_collections::FallibleBox;
        if !self.diagnostic_allocation_failed {
            match <Box<_> as FallibleBox<_>>::try_new(cause) {
                Ok(boxed) => self.set_boxed_cause(boxed),
                Err(_) => self.diagnostic_allocation_failed = true,
            }
        }
    }
    /// 尝试保存驱动交付的具体错误。分配失败时释放载荷并保留主错误类别和消息。
    pub fn set_boxed_cause(&mut self, cause: Box<HostError>) {
        if !self.diagnostic_allocation_failed {
            self.cause = triomphe::Arc::try_new(CauseStorage::Driver(cause))
                .ok()
                .map(ErrorCause);
            self.diagnostic_allocation_failed |= self.cause.is_none();
        } else {
            self.cause = None;
        }
    }

    #[cfg(feature = "std")]
    pub(crate) fn set_panic_cause(&mut self, cause: crate::FatalPanic) {
        if !self.diagnostic_allocation_failed {
            self.cause = triomphe::Arc::try_new(CauseStorage::Panic(cause))
                .ok()
                .map(ErrorCause);
            self.diagnostic_allocation_failed |= self.cause.is_none();
        }
    }
    pub(crate) fn diagnostic_copy(&self) -> Self {
        self.try_diagnostic_copy().unwrap_or_else(|| {
            let mut copy = self.copy_header();
            copy.diagnostic_allocation_failed = true;
            copy.suppressed_truncated |= !self.suppressed.is_empty();
            copy
        })
    }
    pub(crate) fn try_diagnostic_copy(&self) -> Option<Self> {
        // Keep nested suppressed errors off the native stack.
        let mut parents = alloc::vec::Vec::new();
        let mut copy = self.copy_details()?;
        let mut children = self.suppressed.iter();
        loop {
            if let Some(next) = children.next() {
                parents.try_reserve(1).ok()?;
                parents.push((children, copy));
                copy = next.copy_details()?;
                children = next.suppressed.iter();
            } else if let Some((siblings, mut parent)) = parents.pop() {
                parent.suppressed.push(copy);
                children = siblings;
                copy = parent;
            } else {
                return Some(copy);
            }
        }
    }
    fn copy_header(&self) -> Self {
        let mut copy = Self::from_message(self.kind, String::new());
        copy.offset = self.offset;
        copy.incomplete = self.incomplete;
        copy.cause = self.cause.clone();
        copy.diagnostic_allocation_failed = self.diagnostic_allocation_failed;
        copy.suppressed_truncated = self.suppressed_truncated;
        copy
    }
    fn copy_details(&self) -> Option<Self> {
        use alloc::boxed::Box;
        use fallible_collections::FallibleBox;

        fn boxed<T>(value: T) -> Option<Box<T>> {
            <Box<T> as FallibleBox<T>>::try_new(value).ok()
        }
        fn text(value: &str) -> Option<String> {
            let mut copy = String::new();
            copy.try_reserve_exact(value.len()).ok()?;
            copy.push_str(value);
            Some(copy)
        }
        let mut copy = self.copy_header();
        copy.message = text(&self.message)?;
        if let Some(span) = self.span.as_deref() {
            copy.span = Some(boxed(span.clone())?);
        }
        if let Some(condition) = self.condition.as_deref() {
            copy.condition = Some(boxed(condition.clone())?);
        }
        if let Some(raised) = self.raised.as_deref() {
            copy.raised = Some(boxed(raised.copy_for_location(None).ok()?)?);
        }
        if let Some(trace) = self.calls.as_deref() {
            let mut frames = alloc::vec::Vec::new();
            frames.try_reserve_exact(trace.frames.len()).ok()?;
            for frame in &trace.frames {
                frames.push(crate::CallFrame {
                    procedure: text(&frame.procedure)?,
                    span: frame.span.clone(),
                });
            }
            copy.calls = Some(boxed(crate::CallTrace {
                frames,
                truncated: trace.truncated,
                named_bodies: trace.named_bodies,
            })?);
        }
        copy.suppressed
            .try_reserve_exact(self.suppressed.len())
            .ok()?;
        Some(copy)
    }
    pub(crate) fn parameter_error(self, replacement: impl FnOnce() -> Self) -> Self {
        if matches!(
            self.kind,
            ErrorKind::Resource
                | ErrorKind::Cancelled
                | ErrorKind::Fatal
                | ErrorKind::State
                | ErrorKind::Uncaught
                | ErrorKind::Verify
                | ErrorKind::Interrupted
        ) {
            self
        } else {
            replacement()
        }
    }
    pub(crate) fn suppress(&mut self, secondary: Self) {
        self.suppress_with(|| secondary)
    }
    pub(crate) fn suppress_with(&mut self, secondary: impl FnOnce() -> Self) {
        if self.suppressed.try_reserve(1).is_ok() {
            self.suppressed.push(secondary());
        } else {
            self.diagnostic_allocation_failed = true;
            self.suppressed_truncated = true;
        }
    }
    pub(crate) fn is_clean_cancellation(&self) -> bool {
        self.kind == ErrorKind::Cancelled
            && self.suppressed.is_empty()
            && !self.suppressed_truncated
    }
    pub(crate) fn with_cleanup(mut self, mut cleanup: Self) -> Self {
        if cleanup.kind == ErrorKind::Fatal && self.kind != ErrorKind::Fatal {
            cleanup.suppress(self);
            cleanup
        } else {
            self.suppress(cleanup);
            self
        }
    }
    pub fn call_trace(&self) -> &crate::CallTrace {
        static EMPTY: crate::CallTrace = crate::CallTrace {
            frames: alloc::vec::Vec::new(),
            truncated: false,
            named_bodies: 0,
        };
        self.calls.as_deref().unwrap_or(&EMPTY)
    }
    pub fn host(cause: impl core::error::Error + Send + Sync + 'static) -> Self {
        let mut error = Self::try_message(ErrorKind::Host, "Native operation failed");
        error.set_owned_cause(cause);
        error
    }
    pub fn new(kind: ErrorKind, message: impl ToString) -> Self {
        Self::from_message(kind, message.to_string())
    }
    // Physical allocation failure can also deny the storage for the diagnostic.
    pub(crate) fn allocation_failed(message: &str) -> Self {
        Self::try_message(ErrorKind::Resource, message)
    }
    /// 从借用文本创建错误。正文分配失败时保留错误类别，消息为空。
    pub fn try_message(kind: ErrorKind, message: &str) -> Self {
        let mut text = String::new();
        let available = text.try_reserve_exact(message.len()).is_ok();
        if available {
            text.push_str(message);
        }
        let mut failure = Self::from_message(kind, text);
        failure.diagnostic_allocation_failed = !available;
        failure
    }
    pub(crate) fn try_formatted_message(kind: ErrorKind, message: fmt::Arguments<'_>) -> Self {
        struct Text(String);
        impl fmt::Write for Text {
            fn write_str(&mut self, fragment: &str) -> fmt::Result {
                self.0.try_reserve(fragment.len()).map_err(|_| fmt::Error)?;
                self.0.push_str(fragment);
                Ok(())
            }
        }

        let mut text = Text(String::new());
        if fmt::write(&mut text, message).is_ok() {
            return Self::from_message(kind, text.0);
        }
        let mut failure = Self::from_message(kind, String::new());
        failure.diagnostic_allocation_failed = true;
        failure
    }
    pub(crate) fn from_message(kind: ErrorKind, message: String) -> Self {
        Self {
            kind,
            message,
            offset: None,
            span: None,
            incomplete: false,
            diagnostic_allocation_failed: false,
            suppressed_truncated: false,
            raised: None,
            condition: None,
            cause: None,
            suppressed: alloc::vec::Vec::new(),
            calls: None,
        }
    }
    pub(crate) fn at(mut self, offset: usize) -> Self {
        self.offset = Some(offset);
        self
    }
    pub(crate) fn at_source_start(self, name: &str) -> Self {
        self.at_source_position(name, 0, 1, 1)
    }
    pub(crate) fn at_source_position(
        mut self,
        name: &str,
        byte: usize,
        line: usize,
        column: usize,
    ) -> Self {
        self.offset = Some(byte);
        if !self.diagnostic_allocation_failed {
            if let Some(name) = crate::SourceName::try_copy(name) {
                return self.with_span(crate::SourceSpan::synthetic_shared(
                    name, byte, byte, line, column,
                ));
            }
            self.diagnostic_allocation_failed = true;
        }
        self
    }
    pub fn with_span(mut self, span: crate::SourceSpan) -> Self {
        self.offset = Some(span.start_byte);
        self.set_diagnostic_span(span);
        self
    }
    pub(crate) fn set_diagnostic_span(&mut self, span: crate::SourceSpan) {
        if let Some(existing) = self.span.as_deref_mut() {
            *existing = span;
            return;
        }
        let offset = span.start_byte;
        if !self.diagnostic_allocation_failed {
            if let Ok(stored) =
                <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(span)
            {
                self.span = Some(stored);
                return;
            }
            self.diagnostic_allocation_failed = true;
        }
        self.offset.get_or_insert(offset);
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.code(), self.message)?;
        self.write_location(f)
    }
}

impl Error {
    pub(crate) fn write_location(&self, f: &mut impl fmt::Write) -> fmt::Result {
        if let Some(span) = &self.span {
            write!(f, " ({span})")?;
        } else if let Some(offset) = self.offset {
            write!(f, " (byte {offset})")?;
        }
        Ok(())
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn core::error::Error + 'static))
    }
}

pub type Result<T> = core::result::Result<T, Error>;

pub(crate) fn merge_cleanup<T>(primary: Result<T>, cleanup: Result<()>) -> Result<T> {
    match (primary, cleanup) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(error),
        (Err(error), Err(cleanup)) => Err(error.with_cleanup(cleanup)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_diagnostic_copy_preserves_frames_raised_values_and_secondary_order() {
        use alloc::{boxed::Box, vec};
        let span = crate::SourceSpan::synthetic("session", 1, 4, 1, 2);
        let mut failure = Error::new(ErrorKind::Cancelled, "cancelled").with_span(span.clone());
        failure.raised = Some(Box::new(crate::Datum::Vector(vec![
            crate::Datum::Bytevector(vec![0, 255]),
            crate::Datum::Symbol("cancel".into()),
        ])));
        failure.calls = Some(Box::new(crate::CallTrace {
            frames: vec![crate::CallFrame {
                procedure: "f".into(),
                span,
            }],
            truncated: true,
            named_bodies: 1,
        }));
        failure.suppress(
            Error::new(ErrorKind::Host, "first").with_cleanup(Error::new(ErrorKind::Io, "nested")),
        );
        failure.suppress(Error::new(ErrorKind::Io, "last"));
        assert_eq!(failure.diagnostic_copy(), failure);
    }
    #[test]
    fn cancellation_distinguishes_missing_diagnostics_from_lost_cleanup_failure() {
        let mut cancelled = Error::new(ErrorKind::Cancelled, "cancelled");
        cancelled.diagnostic_allocation_failed = true;
        assert!(cancelled.is_clean_cancellation());
        let mut recorded = cancelled.clone();
        recorded.suppress(Error::new(ErrorKind::Io, "close failed"));
        assert!(!recorded.is_clean_cancellation());
        cancelled.suppressed_truncated = true;
        assert!(!cancelled.clone().is_clean_cancellation());
    }
    #[test]
    fn fatal_cleanup_is_primary_and_all_other_failures_are_retained() {
        let ordinary = Error::new(ErrorKind::Io, "operation");
        let fatal = Error::new(ErrorKind::Fatal, "cleanup");
        let merged = ordinary
            .with_cleanup(fatal)
            .with_cleanup(Error::new(ErrorKind::Fatal, "later"));
        assert_eq!(merged.kind, ErrorKind::Fatal);
        assert_eq!(merged.message, "cleanup");
        assert_eq!(merged.suppressed.len(), 2);
        assert_eq!(merged.suppressed[0].message, "operation");
        assert_eq!(merged.suppressed[1].message, "later");
        assert_eq!(merge_cleanup(Ok(42), Ok(())).unwrap(), 42);
        assert_eq!(
            merge_cleanup(Ok(42), Err(merged)).unwrap_err().kind,
            ErrorKind::Fatal
        );
    }
}
