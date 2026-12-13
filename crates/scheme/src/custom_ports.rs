use crate::{
    Error, ErrorKind, Number, Result,
    heap::{Object, Value},
    ports::{Port, port, result_data, snapshot_slice, store},
    primitives::{Action, check_procedure},
    vm::{Bundle, Vm},
};
use alloc::vec::Vec;
use num_traits::Signed;
pub(crate) const INTERNAL: &[&str] = &[
    "%make-custom-port",
    "%custom-handler",
    "%custom-token",
    "%custom-chunk",
    "%custom-read-result",
    "%custom-marked?",
    "%custom-rewind?",
    "%custom-cookie",
    "%custom-marked-result",
    "%custom-write-result",
    "%custom-position-result",
    "%custom-position-argument",
    "%custom-seek-result",
    "%custom-close-result",
    "%custom-join",
];
#[cfg(test)]
#[path = "custom_join_tests.rs"]
mod join_tests;
fn fail(s: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, s)
}
pub(crate) fn scheme(vm: &Vm, name: &str, args: Bundle) -> Result<Action> {
    Ok(Action::Apply(vm.standard_procedure(name)?, args))
}
fn num(vm: &mut Vm, n: u64) -> Result<Value> {
    vm.num(Number::Exact(num_rational::BigRational::from_integer(
        n.into(),
    )))
}
fn token(vm: &Vm, p: &Port, v: &Value, open: bool) -> Result<()> {
    if open && p.closed || vm.number(v)?.as_integer()? != p.revision.into() {
        return Err(fail(
            "Custom port changed during callback or continuation reentry",
        ));
    }
    Ok(())
}
fn single(vm: &Vm, v: &Value) -> Result<Value> {
    if v != &Value::Nil {
        vm.charge_work(1)?;
        vm.heap.get(v)?;
        if let Some((first, Value::Nil, _)) = vm.heap.pair_fields(v) {
            return Ok(first.clone());
        }
    }
    Err(fail("Custom callback must return one value"))
}
pub(crate) fn call(vm: &mut Vm, name: &str, mut a: Bundle) -> Result<Action> {
    call_retained(vm, name, &mut a)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, a: &mut Bundle) -> Result<Action> {
    let expected = match name {
        "%make-custom-port" => 9,
        "%custom-handler"
        | "%custom-position-argument"
        | "%custom-join"
        | "%custom-close-result" => 2,
        "%custom-token" | "%custom-marked?" | "%custom-rewind?" => 1,
        "%custom-chunk" | "%custom-position-result" | "%custom-cookie" => 3,
        "%custom-marked-result" => 5,
        _ => 4,
    };
    if a.len() != expected {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Custom port internal argument count mismatch",
        ));
    }
    if name == "%make-custom-port" {
        if !matches!(vm.heap.get(&a[3]), Ok(Object::String(..))) {
            return Err(fail("Expected custom port identifier string"));
        }
        for (i, v) in a[4..].iter().enumerate() {
            let required = i == 0 && a[1].truth() || i == 1 && a[2].truth();
            if required || *v != Value::Boolean(false) {
                check_procedure(vm, v).map_err(|_| fail("Expected custom port callback"))?;
            }
        }
        let mut p = Port::new(Vec::new(), a[0].truth(), a[1].truth(), a[2].truth());
        p.custom = Some(snapshot_slice(&a[4..])?);
        if p.textual && p.rewindable_custom() {
            p.enable_duplex()?;
        }
        a.truncate(1);
        a[0] = vm.heap.alloc(Object::Port(p))?;
        return Ok(Action::Return(core::mem::take(a)));
    }
    if name == "%custom-join" {
        let textual = crate::ports::port_ref(vm, &a[0])?.textual;
        return crate::custom_join::ChunkJoin::start(vm, a[1].clone(), textual);
    }
    let mut p = port(vm, &a[0])?;
    let handlers = p
        .custom
        .as_ref()
        .ok_or_else(|| fail("Expected custom port"))?;
    let result = match name {
        "%custom-handler" => {
            if p.closed {
                return Err(fail("Closed custom port"));
            }
            let i = vm.number(&a[1])?.as_index(4)?;
            if handlers[i] == Value::Boolean(false) {
                return Err(fail("Custom port capability is unavailable"));
            }
            #[cfg(feature = "std")]
            vm.note_owned_port(&a[0])?;
            handlers[i].clone()
        }
        "%custom-token" => num(vm, p.revision)?,
        "%custom-marked?" => Value::Boolean(p.textual && p.rewindable_custom()),
        "%custom-rewind?" => Value::Boolean(
            p.rewindable_custom() && (p.position < p.data.len() || p.first_text_mark().is_some()),
        ),
        "%custom-cookie" => {
            token(vm, &p, &a[1], true)?;
            single(vm, &a[2])?
        }
        "%custom-chunk" => {
            if p.closed {
                return Err(fail("Closed custom port"));
            }
            let count = vm.number(&a[1])?.as_index(vm.limits.heap_bytes / 4)?;
            let n = count.min(p.data.len() - p.position);
            if n == 0 && count != 0 {
                if p.exhausted {
                    if a[2].truth() {
                        if let Some(marks) = p.bookmarks_mut() {
                            marks.pop_front();
                        }
                        p.exhausted = false;
                        store(vm, &a[0], p)?;
                    }
                    vm.eof.clone()
                } else {
                    Value::Boolean(false)
                }
            } else {
                let v = result_data(vm, &p.data[p.position..p.position + n], p.textual)?;
                if a[2].truth() {
                    p.position += n;
                    if let Some(marks) = p.bookmarks_mut() {
                        marks.drain(..n.min(marks.len()));
                    }
                    if p.position >= 4096 && p.position >= p.data.len() / 2 {
                        p.data.drain(..p.position);
                        p.position = 0;
                    }
                    store(vm, &a[0], p)?;
                }
                v
            }
        }
        "%custom-read-result" | "%custom-marked-result" => {
            token(vm, &p, &a[1], true)?;
            let value = single(vm, &a[3])?;
            let buffer = vm.heap.get(&a[2])?;
            let capacity = match buffer {
                Object::String(s, _) if p.textual => s.len(),
                Object::Bytevector(b, _) if !p.textual => b.len(),
                _ => return Err(fail("Invalid custom callback buffer")),
            };
            let n = vm
                .number(&value)
                .and_then(|n| n.as_index(capacity))
                .map_err(|e| e.parameter_error(|| fail("Invalid custom callback count")))?;
            p.exhausted = n == 0;
            if n > vm.limits.heap_bytes.saturating_sub(p.data.len() * 4) / 4 {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Custom input buffer limit exceeded",
                ));
            }
            p.data
                .try_reserve(n)
                .map_err(|_| Error::allocation_failed("Custom input buffer allocation failed"))?;
            match buffer {
                Object::String(s, _) => p.data.extend(s[..n].iter().map(|&c| c as u32)),
                Object::Bytevector(b, _) => {
                    p.data.extend(b[..n].iter().map(|&byte| u32::from(byte)))
                }
                _ => unreachable!("validated custom input buffer"),
            }
            if name == "%custom-marked-result" {
                if n > 1 {
                    return Err(fail("Expected a single marked character"));
                }
                // An EOF mark restores the source cursor even if a later write grows the port.
                let marks = p
                    .bookmarks_mut()
                    .ok_or_else(|| fail("Expected a textual duplex cursor"))?;
                marks.try_reserve(1).map_err(|_| {
                    Error::try_message(ErrorKind::Resource, "Port bookmark limit exceeded")
                })?;
                marks.push_back(a[4].clone());
            }
            store(vm, &a[0], p)?;
            Value::Unspecified
        }
        "%custom-write-result" => {
            token(vm, &p, &a[1], true)?;
            let requested = vm.number(&a[2])?.as_index(1024)?;
            let value = single(vm, &a[3])?;
            let n = vm
                .number(&value)
                .and_then(|n| n.as_index(requested))
                .map_err(|e| e.parameter_error(|| fail("Invalid custom callback count")))?;
            let count = num(vm, n as u64)?;
            store(vm, &a[0], p)?;
            count
        }
        "%custom-position-result" => {
            token(vm, &p, &a[1], true)?;
            let cookie = single(vm, &a[2])?;
            let result = if p.textual {
                vm.heap.alloc(Object::PortPosition {
                    owner: a[0].clone(),
                    cookie,
                    ahead: snapshot_slice(&p.data[p.position..])?,
                    eof: p.exhausted,
                })?
            } else {
                let pos = vm
                    .number(&cookie)
                    .and_then(|n| n.as_integer())
                    .map_err(|e| e.parameter_error(|| fail("Invalid custom port position")))?
                    - num_bigint::BigInt::from(p.data.len() - p.position);
                if pos.is_negative() {
                    return Err(fail("Negative custom port position"));
                }
                vm.num(Number::Exact(num_rational::BigRational::from_integer(pos)))?
            };
            store(vm, &a[0], p)?;
            result
        }
        "%custom-position-argument" => {
            if p.closed {
                return Err(fail("Closed custom port"));
            }
            if p.textual {
                if let Ok(Object::PortPosition { owner, cookie, .. }) = vm.heap.get(&a[1]) {
                    if *owner != a[0] {
                        return Err(fail("Position belongs to another custom port"));
                    }
                    cookie.clone()
                } else {
                    a[1].clone()
                }
            } else {
                if vm
                    .number(&a[1])
                    .and_then(|n| n.as_integer())
                    .map_err(|e| e.parameter_error(|| fail("Invalid custom port position")))?
                    .is_negative()
                {
                    return Err(fail("Negative custom port position"));
                }
                a[1].clone()
            }
        }
        "%custom-seek-result" => {
            token(vm, &p, &a[1], true)?;
            let (ahead, eof) = if let Ok(Object::PortPosition {
                owner, ahead, eof, ..
            }) = vm.heap.get(&a[2])
            {
                if *owner != a[0] {
                    return Err(fail("Position belongs to another custom port"));
                }
                (snapshot_slice(ahead)?, *eof)
            } else {
                (Vec::new(), false)
            };
            p.position = 0;
            p.data = ahead;
            if let Some(marks) = p.bookmarks_mut() {
                marks.clear();
            }
            p.exhausted = eof;
            store(vm, &a[0], p)?;
            Value::Unspecified
        }
        "%custom-close-result" => {
            token(vm, &p, &a[1], false)?;
            store(vm, &a[0], p)?;
            Value::Unspecified
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown custom port operation",
            ));
        }
    };
    a.truncate(1);
    a[0] = result;
    Ok(Action::Return(core::mem::take(a)))
}
