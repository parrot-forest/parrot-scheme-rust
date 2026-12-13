use super::{arity, bytevector, little};
use crate::{
    Error, ErrorKind, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
    primitives::Action,
};
use alloc::vec::Vec;

const BLOCK: usize = 256;

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Utf8,
    Utf16,
    Utf32,
}

enum Output {
    Bytes(Vec<u8>),
    Text(Vec<char>),
}

pub(crate) struct UtfConversion {
    pub(crate) input: Value,
    at: usize,
    encoding: Encoding,
    little: bool,
    output: Output,
}

impl UtfConversion {
    pub(super) fn start(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
        let encoding = match name {
            "string->utf8" | "utf8->string" => Encoding::Utf8,
            "string->utf16" | "utf16->string" => Encoding::Utf16,
            "string->utf32" | "utf32->string" => Encoding::Utf32,
            _ => {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Unknown UTF conversion",
                ));
            }
        };
        let encode = name.starts_with("string->");
        let (min, max) = match (encoding, encode) {
            (Encoding::Utf8, _) => (1, 1),
            (_, true) => (1, 2),
            (_, false) => (2, 3),
        };
        arity(args, min, max)?;
        let (le, at, len, output) = if encode {
            let le = args.get(1).map(little).transpose()?.unwrap_or(false);
            let Object::String(chars, _) = vm.heap.get(&args[0])? else {
                return Err(Error::try_message(ErrorKind::Type, "Expected string"));
            };
            (le, 0, chars.len(), Output::Bytes(Vec::new()))
        } else {
            let bytes = bytevector(vm, &args[0])?;
            let default = args.get(1).map(little).transpose()?.unwrap_or(false);
            let mandatory = args
                .get(2)
                .is_some_and(|v| !matches!(v, Value::Boolean(false)));
            let (le, at) = match (mandatory, encoding, bytes.as_slice()) {
                (false, Encoding::Utf16, [0xfe, 0xff, ..]) => (false, 2),
                (false, Encoding::Utf16, [0xff, 0xfe, ..]) => (true, 2),
                (false, Encoding::Utf32, [0, 0, 0xfe, 0xff, ..]) => (false, 4),
                (false, Encoding::Utf32, [0xff, 0xfe, 0, 0, ..]) => (true, 4),
                _ => (default, 0),
            };
            (le, at, bytes.len(), Output::Text(Vec::new()))
        };
        let mut work = Self {
            input: args[0].clone(),
            at,
            encoding,
            little: le,
            output,
        };
        if len - at > BLOCK && vm.is_running() {
            return Ok(Action::Work(PendingWork::Utf(work)));
        }
        loop {
            if let Some(result) = work.advance(vm)? {
                return Action::return_values([result]);
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match (&self.output, self.encoding) {
            (Output::Bytes(_), Encoding::Utf8) => "string->utf8",
            (Output::Bytes(_), Encoding::Utf16) => "string->utf16",
            (Output::Bytes(_), Encoding::Utf32) => "string->utf32",
            (Output::Text(_), Encoding::Utf8) => "utf8->string",
            (Output::Text(_), Encoding::Utf16) => "utf16->string",
            (Output::Text(_), Encoding::Utf32) => "utf32->string",
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let result = match &mut self.output {
            Output::Bytes(out) => {
                let Object::String(chars, _) = vm.heap.get(&self.input)? else {
                    return Err(Error::try_message(ErrorKind::Type, "Expected string"));
                };
                let end = self.at.saturating_add(BLOCK).min(chars.len());
                for &c in &chars[self.at..end] {
                    vm.charge_work(1)?;
                    match self.encoding {
                        Encoding::Utf8 => append(out, c.encode_utf8(&mut [0; 4]).as_bytes())?,
                        Encoding::Utf16 => {
                            for &u in c.encode_utf16(&mut [0; 2]).iter() {
                                append(
                                    out,
                                    &if self.little {
                                        u.to_le_bytes()
                                    } else {
                                        u.to_be_bytes()
                                    },
                                )?;
                            }
                        }
                        Encoding::Utf32 => append(
                            out,
                            &if self.little {
                                (c as u32).to_le_bytes()
                            } else {
                                (c as u32).to_be_bytes()
                            },
                        )?,
                    }
                }
                self.at = end;
                if end != chars.len() {
                    return Ok(None);
                }
                Object::Bytevector(core::mem::take(out), true)
            }
            Output::Text(out) => {
                let bytes = bytevector(vm, &self.input)?;
                self.at += decode_block(vm, &bytes[self.at..], self.encoding, self.little, out)?;
                if self.at != bytes.len() {
                    return Ok(None);
                }
                Object::String(core::mem::take(out), true)
            }
        };
        vm.heap.alloc(result).map(Some)
    }
}

fn append<T: Copy>(out: &mut Vec<T>, units: &[T]) -> Result<()> {
    out.try_reserve(units.len())
        .map_err(|_| Error::allocation_failed("UTF conversion allocation failed"))?;
    out.extend_from_slice(units);
    Ok(())
}

fn decode_block(
    vm: &Vm,
    bytes: &[u8],
    encoding: Encoding,
    le: bool,
    out: &mut Vec<char>,
) -> Result<usize> {
    let mut end = BLOCK.min(bytes.len());
    match encoding {
        Encoding::Utf8 => {
            let mut at = 0;
            while at < end {
                let (c, width) =
                    crate::utf8_capture::next(&bytes[at..], true).expect("nonempty final input");
                vm.charge_work(1)?;
                append(out, &[c])?;
                at += width;
            }
            return Ok(at);
        }
        Encoding::Utf16 => {
            let word = |pair: &[u8]| {
                if le {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            };
            // Let the next block inspect both halves of a possible surrogate pair.
            if end < bytes.len() && (0xd800..=0xdbff).contains(&word(&bytes[end - 2..end])) {
                end -= 2;
            }
            let units = bytes[..end].chunks_exact(2).map(word);
            for scalar in core::char::decode_utf16(units) {
                vm.charge_work(1)?;
                append(out, &[scalar.unwrap_or(char::REPLACEMENT_CHARACTER)])?;
            }
            if end % 2 != 0 {
                append(out, &[char::REPLACEMENT_CHARACTER])?;
            }
        }
        Encoding::Utf32 => {
            for bytes in bytes[..end].chunks_exact(4) {
                let word = if le {
                    u32::from_le_bytes(bytes.try_into().unwrap())
                } else {
                    u32::from_be_bytes(bytes.try_into().unwrap())
                };
                vm.charge_work(1)?;
                append(
                    out,
                    &[char::from_u32(word).unwrap_or(char::REPLACEMENT_CHARACTER)],
                )?;
            }
            if end % 4 != 0 {
                append(out, &[char::REPLACEMENT_CHARACTER])?;
            }
        }
    }
    Ok(end)
}
