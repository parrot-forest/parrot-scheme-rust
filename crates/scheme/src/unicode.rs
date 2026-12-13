use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    vm::Vm,
};
use alloc::vec::Vec;
use core::cmp::Ordering;
#[path = "normalization.rs"]
mod normalization;
pub(crate) use normalization::Normalization;
#[path = "casing.rs"]
mod casing;
pub(crate) use casing::Casing;
#[cfg(test)]
#[path = "casing_slice_tests.rs"]
mod casing_slice_tests;
#[cfg(test)]
#[path = "normalization_slice_tests.rs"]
mod normalization_slice_tests;

pub(crate) const NAMES: &[&str] = &[
    "char-upcase",
    "char-downcase",
    "char-titlecase",
    "char-foldcase",
    "char-alphabetic?",
    "char-numeric?",
    "char-whitespace?",
    "char-upper-case?",
    "char-lower-case?",
    "char-title-case?",
    "char-general-category",
    "string-upcase",
    "string-downcase",
    "string-titlecase",
    "string-foldcase",
    "string-normalize-nfd",
    "string-normalize-nfkd",
    "string-normalize-nfc",
    "string-normalize-nfkc",
    "char-ci=?",
    "char-ci<?",
    "char-ci>?",
    "char-ci<=?",
    "char-ci>=?",
    "string-ci=?",
    "string-ci<?",
    "string-ci>?",
    "string-ci<=?",
    "string-ci>=?",
];
const DATA: &[u8] = include_bytes!("unicode-15.1.bin");
pub(crate) const SCALAR_LIMIT: usize = 1_048_576;
fn word(offset: usize) -> u32 {
    u32::from_be_bytes(
        DATA[offset..offset + 4]
            .try_into()
            .expect("checked Unicode table"),
    )
}
fn section(index: usize) -> (usize, usize) {
    let widths = [12, 20, 28, 12];
    let mut offset = 20;
    for (i, width) in widths.iter().enumerate().take(index) {
        offset += word(4 + i * 4) as usize * width;
    }
    (
        offset,
        if index < 4 {
            word(4 + index * 4) as usize
        } else {
            0
        },
    )
}
fn search(section_index: usize, width: usize, key: u32) -> Option<usize> {
    let (base, count) = section(section_index);
    let mut lo = 0;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match word(base + mid * width).cmp(&key) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return Some(base + mid * width),
        }
    }
    None
}
fn properties(c: char) -> u32 {
    let (base, count) = section(0);
    let cp = c as u32;
    let mut lo = 0;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let at = base + mid * 12;
        if cp < word(at) {
            hi = mid;
        } else if cp > word(at + 4) {
            lo = mid + 1;
        } else {
            return word(at + 8);
        }
    }
    0
}
pub(crate) fn category(c: char) -> u32 {
    properties(c) >> 8 & 255
}
pub(crate) fn whitespace(c: char) -> bool {
    properties(c) & 2 != 0
}
fn simple(c: char, operation: usize) -> char {
    search(1, 20, c as u32)
        .map(|at| char::from_u32(word(at + 4 + operation * 4)).expect("Unicode scalar mapping"))
        .unwrap_or(c)
}
fn mapping(c: char, operation: usize) -> Option<&'static str> {
    let at = search(2, 28, c as u32)?;
    let offset = word(at + 4 + operation * 4) as usize;
    if offset == 0 {
        return None;
    }
    let data = &DATA[section(4).0 + offset..];
    let end = data
        .iter()
        .position(|b| *b == 0)
        .expect("Unicode string terminator");
    Some(core::str::from_utf8(&data[..end]).expect("Unicode UTF-8 table"))
}
pub(crate) fn fold_mapping(c: char) -> Option<&'static str> {
    mapping(c, 3)
}
fn full(c: char, operation: usize, out: &mut Vec<char>) {
    match mapping(c, operation) {
        Some(mapped) => out.extend(mapped.chars()),
        None => out.push(c),
    }
}
fn mapped_length(c: char, operation: usize) -> usize {
    mapping(c, operation).map_or(1, |mapped| mapped.chars().count())
}
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn string_length(vm: &Vm, value: &Value) -> Result<usize> {
    match vm.heap.get(value)? {
        Object::String(s, _) => Ok(s.len()),
        _ => Err(assertion("Expected string")),
    }
}
fn character(v: &Value) -> Result<char> {
    if let Value::Character(c) = v {
        Ok(*c)
    } else {
        Err(assertion("Expected character"))
    }
}
pub(crate) fn folded_character(value: &Value) -> Result<char> {
    character(value).map(|c| simple(c, 3))
}
fn combining(c: char) -> u32 {
    properties(c) >> 16 & 255
}
fn compose(a: char, b: char) -> Option<char> {
    let (base, count) = section(3);
    let key = (a as u32, b as u32);
    let mut lo = 0;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let at = base + mid * 12;
        match (word(at), word(at + 4)).cmp(&key) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return char::from_u32(word(at + 8)),
        }
    }
    None
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(
    vm: &mut Vm,
    name: &str,
    mut args: Vec<Value>,
) -> Result<crate::primitives::Action> {
    call_retained(vm, name, &mut args)
}

pub(crate) fn call_retained(
    vm: &mut Vm,
    name: &str,
    args: &mut Vec<Value>,
) -> Result<crate::primitives::Action> {
    use crate::primitives::character_comparison::start;
    use crate::primitives::string_comparison::start as strings;
    match name {
        "string-upcase" => {
            return Casing::start(vm, casing::Operation::Upper, args);
        }
        "string-downcase" => {
            return Casing::start(vm, casing::Operation::Lower, args);
        }
        "string-titlecase" => {
            return Casing::start(vm, casing::Operation::Title, args);
        }
        "string-foldcase" => {
            return Casing::start(vm, casing::Operation::Fold, args);
        }
        "char-ci=?" => return start(vm, "char-ci=?", core::mem::take(args)),
        "char-ci<?" => return start(vm, "char-ci<?", core::mem::take(args)),
        "char-ci>?" => return start(vm, "char-ci>?", core::mem::take(args)),
        "char-ci<=?" => return start(vm, "char-ci<=?", core::mem::take(args)),
        "char-ci>=?" => return start(vm, "char-ci>=?", core::mem::take(args)),
        "string-ci=?" => return strings(vm, "string-ci=?", core::mem::take(args)),
        "string-ci<?" => return strings(vm, "string-ci<?", core::mem::take(args)),
        "string-ci>?" => return strings(vm, "string-ci>?", core::mem::take(args)),
        "string-ci<=?" => return strings(vm, "string-ci<=?", core::mem::take(args)),
        "string-ci>=?" => return strings(vm, "string-ci>=?", core::mem::take(args)),
        _ => {}
    }
    if name.starts_with("string-normalize-") {
        return Normalization::start(vm, name, args);
    }
    crate::primitives::Action::return_values([character_value(name, args)?])
}

pub(crate) fn admit_folded_comparison(vm: &Vm, value: &Value) -> Result<()> {
    let len = string_length(vm, value)?;
    crate::runtime_costs::unicode(vm, len, false, || {
        if len > SCALAR_LIMIT {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Unicode input size limit exceeded",
            ));
        }
        Ok(())
    })
}

fn character_value(name: &str, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Unicode argument count mismatch",
        ));
    }
    if name.starts_with("char") {
        let c = character(&args[0])?;
        let props = properties(c);
        return Ok(match name {
            "char-upcase" => Value::Character(simple(c, 0)),
            "char-downcase" => Value::Character(simple(c, 1)),
            "char-titlecase" => Value::Character(simple(c, 2)),
            "char-foldcase" => Value::Character(simple(c, 3)),
            "char-general-category" => Value::Symbol(
                [
                    "Cn", "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Me", "Mc", "Nd", "Nl", "No", "Zs",
                    "Zl", "Zp", "Cc", "Cf", "Co", "Cs", "Pd", "Ps", "Pe", "Pc", "Po", "Sm", "Sc",
                    "Sk", "So", "Pi", "Pf",
                ][(props >> 8 & 255) as usize]
                    .into(),
            ),
            _ => Value::Boolean(match name {
                "char-alphabetic?" => props & 1 != 0,
                "char-numeric?" => props & 128 != 0,
                "char-whitespace?" => props & 2 != 0,
                "char-upper-case?" => props & 4 != 0,
                "char-lower-case?" => props & 8 != 0,
                _ => props >> 8 & 255 == 3,
            }),
        });
    }
    Err(Error::try_message(
        ErrorKind::State,
        "Unknown Unicode operation",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_tables_are_sorted_and_complete() {
        assert_eq!(word(0), 0x50535531);
        for (section_index, width) in [12, 20, 28].into_iter().enumerate() {
            let (base, count) = section(section_index);
            for row in 1..count {
                assert!(word(base + (row - 1) * width) < word(base + row * width));
            }
        }
        assert_eq!(properties('\u{10ffff}') >> 8 & 255, 0);
        assert_eq!(properties('a') >> 8 & 255, 2);
    }
}
