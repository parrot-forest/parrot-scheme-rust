use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::{Bundle, Vm},
};
use alloc::{vec, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Codec {
    Latin1,
    Utf8,
    Utf16,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Eol {
    None,
    Lf,
    Cr,
    CrLf,
    Nel,
    CrNel,
    Ls,
}
/// 操作系统默认行尾。无操作系统的目标默认采用 LF。
pub const HOST_LINE_SEPARATOR: &str = if cfg!(windows) { "\r\n" } else { "\n" };

impl Eol {
    pub(crate) fn from_separator(separator: &str) -> Self {
        match separator {
            "\r\n" => Self::CrLf,
            "\r" => Self::Cr,
            "\u{85}" => Self::Nel,
            "\r\u{85}" => Self::CrNel,
            "\u{2028}" => Self::Ls,
            _ => Self::Lf,
        }
    }
}
impl Default for Eol {
    fn default() -> Self {
        Self::from_separator(HOST_LINE_SEPARATOR)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mode {
    Ignore,
    Raise,
    Replace,
}
#[derive(Clone, Debug)]
pub(crate) struct Transcoder {
    pub codec: Value,
    pub kind: Codec,
    pub eol: Eol,
    pub mode: Mode,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Decoder {
    started: bool,
    little: bool,
    pending: Option<u32>,
    cr: bool,
    after_cr_bytes: u64,
    trailing_bytes: u64,
}
impl Decoder {
    pub(crate) fn prefetched_bytes(&self) -> u64 {
        self.trailing_bytes
    }
    pub(crate) fn little_endian(&self) -> bool {
        self.little
    }
    pub(crate) fn after_write(&mut self) {
        *self = Self {
            started: true,
            little: self.little,
            ..Self::default()
        };
    }
}
pub(crate) enum Step {
    Unit(u32),
    End,
    Need,
}
pub(crate) const BAD: u32 = 0x110000;
pub(crate) const NAMES: &[&str] = &[
    "latin-1-codec",
    "utf-8-codec",
    "utf-16-codec",
    "native-transcoder",
    "native-eol-style",
    "make-transcoder",
    "transcoder-codec",
    "transcoder-eol-style",
    "transcoder-error-handling-mode",
    "bytevector->string",
    "string->bytevector",
];
fn fail(s: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, s)
}
pub(crate) fn initialize(vm: &mut Vm) -> Result<()> {
    vm.invalidate_vm_collection();
    let codecs = [
        vm.heap.alloc(Object::Codec(Codec::Latin1))?,
        vm.heap.alloc(Object::Codec(Codec::Utf8))?,
        vm.heap.alloc(Object::Codec(Codec::Utf16))?,
    ];
    let native = vm.heap.alloc(Object::Transcoder(Transcoder {
        codec: codecs[1].clone(),
        kind: Codec::Utf8,
        eol: vm.expansion.native_eol,
        mode: Mode::Replace,
    }))?;
    vm.codecs = codecs;
    vm.native_transcoder = native;
    Ok(())
}
pub(crate) fn transcoder(vm: &Vm, v: &Value) -> Result<Transcoder> {
    match vm.heap.get(v) {
        Ok(Object::Transcoder(tx)) => Ok(tx.clone()),
        _ => Err(fail("Expected transcoder")),
    }
}
fn symbol(v: &Value) -> Result<&str> {
    if let Value::Symbol(s) = v {
        Ok(s)
    } else {
        Err(fail("Expected transcoder option"))
    }
}
fn eol_name(e: Eol) -> &'static str {
    match e {
        Eol::None => "none",
        Eol::Lf => "lf",
        Eol::Cr => "cr",
        Eol::CrLf => "crlf",
        Eol::Nel => "nel",
        Eol::CrNel => "crnel",
        Eol::Ls => "ls",
    }
}
fn mode_name(e: Mode) -> &'static str {
    match e {
        Mode::Ignore => "ignore",
        Mode::Raise => "raise",
        Mode::Replace => "replace",
    }
}
fn raw<T: Copy + Into<u32>>(
    vm: &Vm,
    bytes: &[T],
    at: &mut usize,
    tx: &Transcoder,
    d: &mut Decoder,
    eof: bool,
) -> Result<Step> {
    let byte = |index: usize| -> u32 { bytes[index].into() };
    loop {
        vm.charge_work(1)?;
        if *at >= bytes.len() {
            return Ok(if eof { Step::End } else { Step::Need });
        }
        let first = !d.started;
        let cp = match tx.kind {
            Codec::Latin1 => {
                let c = byte(*at);
                *at += 1;
                c
            }
            Codec::Utf16 => {
                if first && bytes.len() - *at >= 2 {
                    let a = byte(*at);
                    let b = byte(*at + 1);
                    if (a == 0xfe && b == 0xff) || (a == 0xff && b == 0xfe) {
                        d.little = a == 0xff;
                        *at += 2;
                        d.started = true;
                        if *at == bytes.len() {
                            return Ok(if eof { Step::End } else { Step::Need });
                        }
                    }
                }
                if bytes.len() - *at < 2 {
                    if !eof {
                        return Ok(Step::Need);
                    }
                    *at = bytes.len();
                    BAD
                } else {
                    let unit = |i: usize| {
                        if d.little {
                            byte(i) | byte(i + 1) << 8
                        } else {
                            byte(i) << 8 | byte(i + 1)
                        }
                    };
                    let a = unit(*at);
                    *at += 2;
                    if (0xd800..=0xdbff).contains(&a) {
                        if !eof && bytes.len() - *at < 2 {
                            *at -= 2;
                            return Ok(Step::Need);
                        }
                        if bytes.len() - *at >= 2 {
                            let b = unit(*at);
                            if (0xdc00..=0xdfff).contains(&b) {
                                *at += 2;
                                0x10000 + ((a - 0xd800) << 10) + b - 0xdc00
                            } else {
                                BAD
                            }
                        } else {
                            BAD
                        }
                    } else if (0xdc00..=0xdfff).contains(&a) {
                        BAD
                    } else {
                        a
                    }
                }
            }
            Codec::Utf8 => {
                let start = *at;
                let a = byte(start);
                *at += 1;
                let width = match a {
                    0..=0x7f => 1,
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => 0,
                };
                if width == 1 {
                    a
                } else if width == 0 {
                    BAD
                } else {
                    let mut cp = a & (0x7f >> width);
                    let mut valid = true;
                    for i in 1..width {
                        let Some(&b) = bytes.get(start + i) else {
                            if !eof {
                                *at = start;
                                return Ok(Step::Need);
                            }
                            valid = false;
                            break;
                        };
                        let b: u32 = b.into();
                        if !(0x80..=0xbf).contains(&b)
                            || i == 1
                                && ((a == 0xe0 && b < 0xa0)
                                    || (a == 0xed && b > 0x9f)
                                    || (a == 0xf0 && b < 0x90)
                                    || (a == 0xf4 && b > 0x8f))
                        {
                            valid = false;
                            break;
                        }
                        *at += 1;
                        cp = (cp << 6) | (b & 63);
                    }
                    if valid && char::from_u32(cp).is_some() {
                        cp
                    } else {
                        BAD
                    }
                }
            }
        };
        d.started = true;
        if cp == BAD {
            match tx.mode {
                Mode::Ignore => continue,
                Mode::Replace => return Ok(Step::Unit(0xfffd)),
                Mode::Raise => return Ok(Step::Unit(BAD)),
            }
        }
        if first && cp == 0xfeff && tx.kind == Codec::Utf8 {
            continue;
        }
        return Ok(Step::Unit(cp));
    }
}
pub(crate) fn next(
    vm: &Vm,
    bytes: &[u8],
    at: &mut usize,
    tx: &Transcoder,
    d: &mut Decoder,
) -> Result<Option<u32>> {
    Ok(match next_stream(vm, bytes, at, tx, d, true)? {
        Step::Unit(c) => Some(c),
        Step::End => None,
        Step::Need => unreachable!("complete byte source"),
    })
}
pub(crate) fn next_stream<T: Copy + Into<u32>>(
    vm: &Vm,
    bytes: &[T],
    at: &mut usize,
    tx: &Transcoder,
    d: &mut Decoder,
    eof: bool,
) -> Result<Step> {
    d.trailing_bytes = 0;
    if d.cr {
        let before = *at;
        let after = raw(vm, bytes, at, tx, d, eof)?;
        d.after_cr_bytes = d
            .after_cr_bytes
            .checked_add((*at - before) as u64)
            .ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Port byte position exceeded")
            })?;
        if matches!(after, Step::Need) {
            return Ok(Step::Need);
        }
        d.cr = false;
        if !matches!(after, Step::Unit(10 | 0x85)) {
            // A lone CR ends before the bytes inspected to classify the following scalar.
            d.trailing_bytes = d.after_cr_bytes;
            if let Step::Unit(c) = after {
                d.pending = Some(c);
            }
        }
        return Ok(Step::Unit(10));
    }
    let cp = match d
        .pending
        .take()
        .map(|c| Ok(Step::Unit(c)))
        .unwrap_or_else(|| raw(vm, bytes, at, tx, d, eof))?
    {
        Step::Unit(c) => c,
        other => return Ok(other),
    };
    if tx.eol == Eol::None {
        return Ok(Step::Unit(cp));
    }
    match cp {
        13 => {
            d.after_cr_bytes = 0;
            d.cr = true;
            next_stream(vm, bytes, at, tx, d, eof)
        }
        0x85 | 0x2028 => Ok(Step::Unit(10)),
        _ => Ok(Step::Unit(cp)),
    }
}
pub(crate) fn encode<'a>(
    cp: u32,
    tx: &Transcoder,
    first: &mut bool,
    buffer: &'a mut [u8; 6],
) -> core::result::Result<&'a [u8], u32> {
    let text: &[u32] = if cp == 10 {
        match tx.eol {
            Eol::Cr => &[13],
            Eol::CrLf => &[13, 10],
            Eol::Nel => &[0x85],
            Eol::CrNel => &[13, 0x85],
            Eol::Ls => &[0x2028],
            _ => &[10],
        }
    } else {
        core::slice::from_ref(&cp)
    };
    // Two BOM bytes plus one surrogate pair or a translated two-unit EOL.
    let mut used = 0;
    let mut emit = |bytes: &[u8]| {
        buffer[used..used + bytes.len()].copy_from_slice(bytes);
        used += bytes.len();
    };
    if tx.kind == Codec::Utf16 && *first {
        emit(&[0xfe, 0xff]);
    }
    for &c in text {
        match tx.kind {
            Codec::Latin1 => {
                if c <= 255 {
                    emit(&[c as u8]);
                } else {
                    match tx.mode {
                        Mode::Ignore => continue,
                        Mode::Replace => emit(b"?"),
                        Mode::Raise => return Err(cp),
                    }
                }
            }
            Codec::Utf8 => {
                let mut buf = [0; 4];
                emit(
                    char::from_u32(c)
                        .expect("encoder scalar")
                        .encode_utf8(&mut buf)
                        .as_bytes(),
                );
            }
            Codec::Utf16 => {
                let mut buf = [0; 2];
                for u in char::from_u32(c)
                    .expect("encoder scalar")
                    .encode_utf16(&mut buf)
                {
                    emit(&u.to_be_bytes());
                }
            }
        }
    }
    if used != 0 {
        *first = false;
    }
    Ok(&buffer[..used])
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, mut a: Bundle) -> Result<Action> {
    call_retained(vm, name, &mut a)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, a: &mut Bundle) -> Result<Action> {
    let (min, max) = match name {
        "make-transcoder" => (1, 3),
        "bytevector->string" | "string->bytevector" => (2, 2),
        n if n.starts_with("transcoder-") => (1, 1),
        _ => (0, 0),
    };
    if a.len() < min || a.len() > max {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Codec argument count mismatch",
        ));
    }
    let value = match name {
        "latin-1-codec" => vm.codecs[0].clone(),
        "utf-8-codec" => vm.codecs[1].clone(),
        "utf-16-codec" => vm.codecs[2].clone(),
        "native-transcoder" => vm.native_transcoder.clone(),
        "native-eol-style" => Value::symbol(eol_name(vm.expansion.native_eol))?,
        "make-transcoder" => {
            let kind = match vm.heap.get(&a[0]) {
                Ok(Object::Codec(c)) => *c,
                _ => return Err(fail("Expected codec")),
            };
            let eol = match a
                .get(1)
                .map(symbol)
                .transpose()?
                .unwrap_or(eol_name(vm.expansion.native_eol))
            {
                "none" => Eol::None,
                "lf" => Eol::Lf,
                "cr" => Eol::Cr,
                "crlf" => Eol::CrLf,
                "nel" => Eol::Nel,
                "crnel" => Eol::CrNel,
                "ls" => Eol::Ls,
                _ => return Err(fail("Invalid EOL style")),
            };
            let mode = match a.get(2).map(symbol).transpose()?.unwrap_or("replace") {
                "ignore" => Mode::Ignore,
                "raise" => Mode::Raise,
                "replace" => Mode::Replace,
                _ => return Err(fail("Invalid encoding error mode")),
            };
            vm.heap.alloc(Object::Transcoder(Transcoder {
                codec: a[0].clone(),
                kind,
                eol,
                mode,
            }))?
        }
        "transcoder-codec" => transcoder(vm, &a[0])?.codec,
        "transcoder-eol-style" => Value::symbol(eol_name(transcoder(vm, &a[0])?.eol))?,
        "transcoder-error-handling-mode" => Value::symbol(mode_name(transcoder(vm, &a[0])?.mode))?,
        "bytevector->string" => {
            let bytes = match vm.heap.get(&a[0]) {
                Ok(Object::Bytevector(bytes, _)) => bytes.as_slice(),
                _ => return Err(fail("Expected bytevector")),
            };
            let tx = transcoder(vm, &a[1])?;
            let mut at = 0;
            let mut d = Decoder::default();
            let mut out = Vec::new();
            while let Some(cp) = next(vm, bytes, &mut at, &tx, &mut d)? {
                if cp == BAD {
                    return crate::ports::io_failure(
                        vm,
                        Value::Boolean(false),
                        "&i/o-decoding",
                        vec![],
                        false,
                    );
                }
                if out.len() >= vm.limits.heap_bytes / 4 {
                    return Err(Error::try_message(
                        ErrorKind::Resource,
                        "Decoded text exceeds heap limit",
                    ));
                }
                out.try_reserve(1)
                    .map_err(|_| Error::allocation_failed("Decoded string allocation failed"))?;
                out.push(char::from_u32(cp).expect("decoder scalar"));
            }
            vm.heap.alloc(Object::String(out, true))?
        }
        "string->bytevector" => {
            let text = match vm.heap.get(&a[0]) {
                Ok(Object::String(text, _)) => text.as_slice(),
                _ => return Err(fail("Expected string")),
            };
            let tx = transcoder(vm, &a[1])?;
            let mut first = true;
            let mut out = Vec::new();
            for &c in text {
                vm.charge_work(1)?;
                match encode(c as u32, &tx, &mut first, &mut [0; 6]) {
                    Ok(b) => {
                        if b.len() > vm.limits.heap_bytes.saturating_sub(out.len()) {
                            return Err(Error::try_message(
                                ErrorKind::Resource,
                                "Encoded bytes exceed heap limit",
                            ));
                        }
                        out.try_reserve(b.len()).map_err(|_| {
                            Error::allocation_failed("Encoded bytevector allocation failed")
                        })?;
                        out.extend_from_slice(b);
                    }
                    Err(_) => {
                        return crate::ports::io_failure(
                            vm,
                            Value::Boolean(false),
                            "&i/o-encoding",
                            crate::vm::return_bundle([Value::Character(c)])?,
                            false,
                        );
                    }
                }
            }
            if out.len() > 1_048_576 {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Encoded bytevector exceeds limit",
                ));
            }
            vm.heap.alloc(Object::Bytevector(out, true))?
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown codec procedure",
            ));
        }
    };
    Action::return_values([value])
}

#[cfg(test)]
mod fixed_codec_publication {
    use super::*;

    #[test]
    fn fixed_objects_codec_initialization_publishes_complete_roots() {
        let mut vm = Vm::default();
        for allowed in 0..4 {
            let previous = vm.codecs.clone();
            let native = vm.native_transcoder.clone();
            let old_limit = vm.heap.set_test_object_limit(vm.heap.live + allowed);
            let error = initialize(&mut vm).expect_err("object limit");
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(vm.codecs, previous, "allowed {allowed}");
            assert_eq!(vm.native_transcoder, native);
            vm.heap.set_test_object_limit(old_limit);
            vm.try_collect_garbage().unwrap();
            assert_eq!(transcoder(&vm, &native).unwrap().codec, vm.codecs[1]);
        }
        initialize(&mut vm).unwrap();
        assert_eq!(vm.codecs.len(), 3);
        assert_eq!(
            transcoder(&vm, &vm.native_transcoder).unwrap().codec,
            vm.codecs[1]
        );
        assert_eq!(
            vm.eval("(eq? (utf-8-codec) (transcoder-codec (native-transcoder)))")
                .unwrap()
                .values,
            ["#t"]
        );
    }
}

#[cfg(test)]
#[test]
fn fixed_objects_eof_is_a_vm_root_after_bootstrap_and_failed_startup() {
    let blocked = Vm::new(crate::Limits {
        heap_objects: 1,
        ..Default::default()
    });
    assert_eq!(
        blocked.err().expect("EOF needs the second slot").kind,
        ErrorKind::Resource
    );
    let mut vm = Vm::default();
    let original = vm.eof.clone();
    vm.try_collect_garbage().unwrap();
    assert!(matches!(vm.heap.get(&original), Ok(Object::Eof)));
    assert_eq!(
        vm.eval("(eq? (eof-object) (get-datum (open-string-input-port \"\")))")
            .unwrap()
            .values,
        ["#t"]
    );
}
