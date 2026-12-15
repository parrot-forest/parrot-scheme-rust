use super::{Datum, Error, ErrorKind, Object, Result, Value, Vm, object_id};
use alloc::{boxed::Box, string::String, vec::Vec};

enum Frame {
    Vector {
        id: usize,
        at: usize,
        values: Vec<Datum>,
        depth: usize,
    },
    List {
        ids: Vec<usize>,
        values: Vec<Datum>,
        tail: Value,
        dotted: bool,
        depth: usize,
    },
}

fn allocation() -> Error {
    Error::allocation_failed("Host datum export workspace allocation failed")
}
pub(super) fn copy_chars(chars: &[char]) -> Result<String> {
    let mut text = String::new();
    text.try_reserve_exact(chars.iter().map(|c| c.len_utf8()).sum())
        .map_err(|_| allocation())?;
    text.extend(chars.iter().copied());
    Ok(text)
}
/// 分两遍处理长消息。先确定 UTF-8 字节数以便精确预留，再逐段编码。
pub(crate) struct UncaughtMessage {
    pub(crate) condition: Value,
    source: Value,
    kind: ErrorKind,
    span: Option<crate::SourceSpan>,
    offset: usize,
    byte_length: usize,
    message: Option<String>,
    display: Option<String>,
}

impl UncaughtMessage {
    pub(super) const CHUNK: usize = 256;

    pub(super) fn new(
        condition: Value,
        source: Value,
        kind: ErrorKind,
        span: Option<crate::SourceSpan>,
    ) -> Result<Box<Self>> {
        <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Self {
            condition,
            source,
            kind,
            span,
            offset: 0,
            byte_length: 0,
            message: None,
            display: None,
        })
        .map_err(|_| allocation())
    }

    pub(crate) fn advance(
        &mut self,
        vm: &mut Vm,
        prepared_failure: &mut Option<String>,
    ) -> Result<()> {
        self.advance_message(vm, prepared_failure)
            .map_err(|mut error| {
                if error.kind == ErrorKind::Uncaught {
                    error.kind = self.kind;
                }
                if let Some(span) = self.span.take() {
                    error = error.with_span(span);
                }
                error
            })
    }

    fn advance_message(
        &mut self,
        vm: &mut Vm,
        prepared_failure: &mut Option<String>,
    ) -> Result<()> {
        // condition 是 GC 根，source 指向该条件不可变的 &message 字段。
        let Object::String(chars, _) = vm.heap.get(&self.source)? else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Missing condition message",
            ));
        };
        let end = self.offset.saturating_add(Self::CHUNK).min(chars.len());
        let chunk = &chars[self.offset..end];
        let bytes: usize = chunk.iter().map(|c| c.len_utf8()).sum();
        self.offset = end;
        if let Some(message) = &mut self.message {
            message.try_reserve(bytes).map_err(|_| allocation())?;
            let begin = message.len();
            message.extend(chunk.iter().copied());
            if let Some(display) = self.display.as_mut() {
                if display.try_reserve(bytes).is_ok() {
                    display.push_str(&message[begin..]);
                } else {
                    self.display = None;
                }
            }
            if end == chars.len() {
                let mut failure =
                    vm.export_uncaught(self.condition.clone(), core::mem::take(message))?;
                if self.display.is_none() {
                    failure = vm.locate_error(failure);
                    failure.diagnostic_allocation_failed = true;
                }
                *prepared_failure = self.display.take();
                return Err(failure);
            }
        } else {
            self.byte_length = self.byte_length.checked_add(bytes).ok_or_else(allocation)?;
            if end == chars.len() {
                let mut message = String::new();
                message
                    .try_reserve_exact(self.byte_length)
                    .map_err(|_| allocation())?;
                self.message = Some(message);
                self.offset = 0;
                let location = self.span.as_ref().or(vm.last_span.as_ref());
                // 两个 usize 的十进制位数至多各为 usize::BITS，另留格式分隔符。
                let suffix = location
                    .map_or_else(|| vm.debug_event().source.name.len(), |s| s.name.len())
                    .saturating_add(2 * usize::BITS as usize + 8);
                let kind = self.kind.code();
                let capacity = self
                    .byte_length
                    .saturating_add(kind.len() + 2)
                    .saturating_add(suffix);
                let mut display = String::new();
                if display.try_reserve_exact(capacity).is_ok() {
                    display.push_str(kind);
                    display.push_str(": ");
                    self.display = Some(display);
                }
            }
        }
        Ok(())
    }
}

fn restricted() -> Error {
    Error::try_message(
        ErrorKind::Restriction,
        "Eval datum exceeds structural limit",
    )
}
fn pair_work(vm: &Vm, eval: bool, work: &mut usize) -> Result<()> {
    if eval || vm.running {
        vm.charge_work(1)?;
    }
    if eval {
        *work += 1;
        if *work > 1_048_576 {
            return Err(restricted());
        }
    }
    Ok(())
}
fn push(vm: &Vm, frames: &mut Vec<Frame>, frame: Frame) -> Result<()> {
    vm.export_workspace(0, core::mem::size_of::<Frame>())?;
    frames.try_reserve(1).map_err(|_| allocation())?;
    frames.push(frame);
    Ok(())
}

/// Own every partially converted tree across a failed conversion. The pending
/// frame remains here while fallible reservations and validation run.
#[derive(Default)]
pub(crate) struct ExportWorkspace {
    frames: Vec<Frame>,
    frame: Option<Frame>,
    result: Option<Datum>,
    active: Option<crate::compiler::syntax_rules::retirement::RetiredSyntax>,
}
type RetiredSyntax = crate::compiler::syntax_rules::retirement::RetiredSyntax;

impl ExportWorkspace {
    pub(crate) fn workspace_bytes(&self) -> usize {
        self.active
            .as_ref()
            .map_or(0, RetiredSyntax::workspace_bytes)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
            && self.frame.is_none()
            && self.result.is_none()
            && self.active.is_none()
    }
    pub(crate) fn advance(&mut self, limit: usize) -> Result<bool> {
        if let Some(active) = &mut self.active {
            if active.advance(64, limit)? {
                self.active = None;
            }
            return Ok(false);
        }
        if let Some(result) = self.result.take() {
            self.active = Some(RetiredSyntax::runtime(result));
        } else if let Some(frame) = self.frame.take().or_else(|| self.frames.pop()) {
            let values = match frame {
                Frame::List { values, .. } | Frame::Vector { values, .. } => values,
            };
            self.active = Some(RetiredSyntax::runtime(Datum::Vector(values)));
        }
        Ok(self.is_empty())
    }
    fn run(&mut self, vm: &Vm, value: &Value, eval: bool) -> Result<Datum> {
        let mut next = (value.clone(), 0);
        let mut path = super::printer::ActivePath::default();
        let mut work = 0;
        fn invalid_eval_datum() -> Error {
            Error::try_message(
                ErrorKind::Assertion,
                "Value has no eval datum representation",
            )
        }
        let enter = |path: &mut super::printer::ActivePath, id| {
            if eval {
                path.enter(id, None, "Cyclic eval datum")
                    .map_err(|mut error| {
                        if error.kind == ErrorKind::Assertion {
                            error.kind = ErrorKind::Syntax;
                        }
                        error
                    })
            } else {
                path.enter(id, None, "Cyclic value cannot cross datum boundary")
            }
        };
        'visit: loop {
            let (value, depth) = next;
            if vm.running {
                vm.cancellation.check()?;
            }
            pair_work(vm, eval, &mut work)?;
            if eval && depth > 128 {
                return Err(restricted());
            }
            if depth > vm.limits.syntax_depth {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Value traversal depth exceeded",
                ));
            }
            self.result = Some(match &value {
                Value::Unspecified if eval => return Err(invalid_eval_datum()),
                Value::Unspecified => Datum::Unspecified,
                Value::Nil => Datum::list(Vec::new()),
                Value::Boolean(b) => Datum::Boolean(*b),
                Value::Character(c) => Datum::Character(*c),
                Value::Symbol(s) => {
                    vm.export_workspace(s.len(), 64usize.saturating_add(s.len()))?;
                    let mut symbol = String::new();
                    symbol
                        .try_reserve_exact(s.len())
                        .map_err(|_| allocation())?;
                    symbol.push_str(s);
                    Datum::Symbol(symbol)
                }
                Value::Object(id) => {
                    vm.export_workspace(0, 64)?;
                    enter(&mut path, *id)?;
                    let result = match vm.heap.get(&value)? {
                        Object::Number(n) => Datum::Number(if vm.running {
                            crate::runtime_costs::copy_number(vm, n)?
                        } else {
                            n.try_copy()?
                        }),
                        Object::String(s, _) => {
                            vm.export_workspace(
                                s.len(),
                                64usize.saturating_add(s.len().saturating_mul(4)),
                            )?;
                            if vm.heap.has_uniform_tail(*id) {
                                let mut text = String::new();
                                text.try_reserve_exact(s.len().saturating_mul(s[0].len_utf8()))
                                    .map_err(|_| allocation())?;
                                text.extend(core::iter::repeat_n(s[0], s.len()));
                                Datum::String(text)
                            } else {
                                Datum::String(copy_chars(s)?)
                            }
                        }
                        Object::Bytevector(bytes, _) => {
                            vm.export_workspace(bytes.len(), 64usize.saturating_add(bytes.len()))?;
                            let mut result = Vec::new();
                            result
                                .try_reserve_exact(bytes.len())
                                .map_err(|_| allocation())?;
                            if vm.heap.has_uniform_tail(*id) {
                                result.resize(bytes.len(), bytes[0]);
                            } else {
                                result.extend_from_slice(bytes);
                            }
                            Datum::Bytevector(result)
                        }
                        Object::Vector(values, _) => {
                            vm.export_workspace(
                                values.len(),
                                64usize.saturating_add(
                                    values.len().saturating_mul(core::mem::size_of::<Datum>()),
                                ),
                            )?;
                            let mut result = Vec::new();
                            result
                                .try_reserve_exact(values.len())
                                .map_err(|_| allocation())?;
                            if let Some(first) = values.first() {
                                push(
                                    vm,
                                    &mut self.frames,
                                    Frame::Vector {
                                        id: *id,
                                        at: 1,
                                        values: result,
                                        depth,
                                    },
                                )?;
                                next = (first.clone(), depth + 1);
                                continue 'visit;
                            }
                            Datum::Vector(result)
                        }
                        Object::Pair(..) | Object::PagedPair => {
                            let (car, cdr, _) = vm.heap.pair_fields(&value).expect("pair fields");
                            if eval {
                                pair_work(vm, true, &mut work)?;
                            }
                            vm.export_workspace(
                                0,
                                core::mem::size_of::<Datum>()
                                    .saturating_add(core::mem::size_of::<usize>()),
                            )?;
                            let mut values = Vec::new();
                            values.try_reserve_exact(1).map_err(|_| allocation())?;
                            let mut ids = Vec::new();
                            ids.try_reserve_exact(1).map_err(|_| allocation())?;
                            ids.push(*id);
                            // Only empty output containers are passed to push;
                            // its own reservation failure cannot discard a tree.
                            push(
                                vm,
                                &mut self.frames,
                                Frame::List {
                                    ids,
                                    values,
                                    tail: cdr,
                                    dotted: false,
                                    depth,
                                },
                            )?;
                            next = (car.clone(), depth + 1);
                            continue 'visit;
                        }
                        _ if eval => return Err(invalid_eval_datum()),
                        _ => {
                            return Err(Error::try_message(
                                ErrorKind::Type,
                                "Procedure/environment cannot cross datum boundary",
                            ));
                        }
                    };
                    path.leave(*id);
                    result
                }
                _ if eval => return Err(invalid_eval_datum()),
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::Type,
                        "Procedure cannot cross datum boundary",
                    ));
                }
            });
            loop {
                self.frame = self.frames.pop();
                match self.frame.as_mut() {
                    None => return Ok(self.result.take().expect("completed datum")),
                    Some(Frame::Vector {
                        id,
                        at,
                        values,
                        depth,
                    }) => {
                        values.push(self.result.take().expect("completed vector child"));
                        let Object::Vector(source, _) = vm.heap.get(&Value::Object(*id))? else {
                            unreachable!()
                        };
                        if let Some(value) = source.get(*at) {
                            next = (value.clone(), *depth + 1);
                            *at += 1;
                            self.frames.push(self.frame.take().unwrap());
                            continue 'visit;
                        }
                        path.leave(*id);
                        self.result = Some(Datum::Vector(core::mem::take(values)));
                    }
                    Some(Frame::List {
                        ids,
                        values,
                        tail,
                        dotted,
                        depth,
                    }) => {
                        if *dotted {
                            for id in core::mem::take(ids).into_iter().rev() {
                                path.leave(id);
                            }
                            // Reserve the box before moving the completed tail.
                            // FallibleBox::try_new consumes its argument on Err.
                            let mut boxed =
                                <Box<_> as fallible_collections::FallibleBox<_>>::try_new(
                                    Datum::Unspecified,
                                )
                                .map_err(|_| allocation())?;
                            *boxed = self.result.take().expect("completed dotted tail");
                            self.result = Some(Datum::List(core::mem::take(values), Some(boxed)));
                        } else {
                            values.push(self.result.take().expect("completed list child"));
                            if let Some((car, cdr, _)) = vm.heap.pair_fields(tail) {
                                let id = object_id(tail)?;
                                vm.export_workspace(
                                    0,
                                    64usize
                                        .saturating_add(core::mem::size_of::<usize>())
                                        .saturating_add(core::mem::size_of::<Datum>()),
                                )?;
                                enter(&mut path, id)?;
                                ids.try_reserve(1).map_err(|_| allocation())?;
                                values.try_reserve(1).map_err(|_| allocation())?;
                                ids.push(id);
                                pair_work(vm, eval, &mut work)?;
                                *tail = cdr;
                                next = (car.clone(), *depth + 1);
                                self.frames.push(self.frame.take().unwrap());
                                continue 'visit;
                            }
                            if *tail != Value::Nil {
                                vm.export_workspace(0, core::mem::size_of::<Datum>())?;
                                next = (core::mem::replace(tail, Value::Nil), *depth + 1);
                                *dotted = true;
                                self.frames.push(self.frame.take().unwrap());
                                continue 'visit;
                            }
                            for id in core::mem::take(ids).into_iter().rev() {
                                path.leave(id);
                            }
                            self.result = Some(Datum::List(core::mem::take(values), None));
                        }
                    }
                }
                self.frame = None;
            }
        }
    }
}
impl Drop for ExportWorkspace {
    fn drop(&mut self) {
        if let Some(result) = self.result.take() {
            drop(RetiredSyntax::runtime(result));
        }
        while let Some(frame) = self.frame.take().or_else(|| self.frames.pop()) {
            let values = match frame {
                Frame::List { values, .. } | Frame::Vector { values, .. } => values,
            };
            drop(RetiredSyntax::runtime(Datum::Vector(values)));
        }
    }
}
pub(super) fn export(vm: &Vm, value: &Value, eval: bool) -> Result<Datum> {
    ExportWorkspace::default().run(vm, value, eval)
}
pub(crate) fn export_eval(vm: &mut Vm, value: &Value) -> Result<Datum> {
    let mut workspace = ExportWorkspace::default();
    let result = workspace.run(vm, value, true);
    vm.retire_export_workspace(workspace);
    result
}

#[cfg(test)]
mod uncaught_tests {
    use super::*;
    use crate::{RunState, native_work::PendingWork};
    use alloc::string::ToString;

    fn in_message(vm: &Vm) -> bool {
        matches!(vm.native_work, Some(PendingWork::Uncaught(_)))
    }

    #[test]
    fn coded_host_raise_keeps_its_original_condition_and_port_location() {
        let mut vm = Vm::default();
        let result = vm
            .eval("(condition (make-message-condition (make-string 1025 #\\x3bb)))")
            .unwrap();
        let condition = vm.roots.get(&result.objects[0]).unwrap();
        let span = crate::SourceSpan::synthetic("<input-port>", 25, 25, 3, 7);
        vm.start_named("caller.ss", "42").unwrap();
        vm.raise_from(condition.clone(), false, ErrorKind::Reader, Some(&span))
            .unwrap();
        let error = loop {
            vm.try_collect_garbage().unwrap();
            match vm.run_slice(1) {
                Ok(RunState::Yielded) => (),
                Err(error) => break error,
                _ => panic!("expected reader failure"),
            }
        };
        assert_eq!(error.kind, ErrorKind::Reader);
        assert_eq!(error.span.as_deref(), Some(&span));
        assert_eq!(
            vm.roots.get(error.condition.as_ref().unwrap()).unwrap(),
            condition
        );
        assert_eq!(
            vm.debugger.failure_snapshot().unwrap().failure,
            error.to_string()
        );
    }

    #[test]
    fn uncaught_message_survives_collection_cancellation_and_reuse() {
        let mut vm = Vm::default();
        vm.eval("(define msg (make-string 1025 #\\x1f642)) (define saved (condition (make-message-condition msg)))").unwrap();
        for program in [
            "(raise saved)",
            "(raise-continuable saved)",
            "(error #f msg)",
            "(assertion-violation #f msg)",
        ] {
            for cancel_at in [Some(1), Some(6), None] {
                vm.start_named("wide-raise.ss", program).unwrap();
                while !in_message(&vm) {
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                let mut slices = 0;
                let error = loop {
                    vm.try_collect_garbage().unwrap();
                    if cancel_at == Some(slices) {
                        vm.cancel();
                    }
                    match vm.run_slice(1) {
                        Err(error) => break error,
                        Ok(RunState::Yielded) => slices += 1,
                        _ => panic!("unexpected terminal state"),
                    }
                };
                if cancel_at.is_some() {
                    assert_eq!(error.kind, ErrorKind::Cancelled);
                } else {
                    assert!(slices >= 5);
                    assert_eq!(error.kind, ErrorKind::Uncaught);
                    assert_eq!(error.message, "🙂".repeat(1025));
                    assert!(error.condition.is_some());
                    assert_eq!(error.span.as_ref().unwrap().name.as_ref(), "wide-raise.ss");
                    assert_eq!(
                        vm.debugger.failure_snapshot().unwrap().failure,
                        error.to_string()
                    );
                }
                assert!(!in_message(&vm));
                assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
            }
        }
    }
}
