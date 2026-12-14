use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::Vm,
};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Progress {
    pub size: usize,
    pub bytes: usize,
    pub prefix: bool,
    pub escapes: bool,
    pub escape: u8,
    scalar: crate::reader::HexScalar,
}
#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub owner: Value,
    pub chars: Vec<char>,
    pub progress: Progress,
}

pub(crate) fn atom(vm: &mut Vm, owner: Value, text: &str) -> Result<Action> {
    let (result, bytes) =
        crate::reader::read_port_one(text, &vm.limits, vm.heap.budget.as_ref(), &vm.cancellation);
    match result {
        Ok(Some(datum)) if bytes == text.len() => {
            Action::return_values([vm.import(&datum, true, 0)?])
        }
        Err(mut error) if matches!(error.kind, ErrorKind::Reader | ErrorKind::Restriction) => {
            let (line, column) = crate::reader::port_coordinates(&text[..bytes], &vm.cancellation)?;
            let message = crate::ports::reader_message(
                "<input-token>",
                line,
                column,
                error.kind,
                &error.message,
            )?;
            if error.kind == ErrorKind::Restriction {
                let port = crate::ports::port_ref(vm, &owner)?;
                error.message = message;
                return Err(error.with_span(crate::SourceSpan::synthetic_static(
                    "<input-port>",
                    port.reader_byte,
                    port.reader_byte,
                    port.reader_line,
                    port.reader_column,
                )));
            }
            crate::ports::lexical_failure(vm, owner, &message)
        }
        Err(error) => Err(error),
        _ => crate::ports::lexical_failure(vm, owner, "Invalid datum in input port"),
    }
}
fn initial_characters(vm: &Vm, list: &Value) -> Result<Vec<char>> {
    let mut spine = crate::vm::list_spine::ListSpine::new(list.clone());
    let mut chars = Vec::new();
    let mut invalid_character = false;
    // Validate the entire list spine before reporting an invalid element.
    while !spine.visit_chunk(vm, |element| {
        if let Value::Character(c) = element {
            if !invalid_character {
                chars.try_reserve(1).map_err(|_| {
                    Error::allocation_failed("Reader token buffer allocation failed")
                })?;
                chars.push(*c);
            }
        } else {
            invalid_character = true;
        }
        Ok(())
    })? {}
    if invalid_character {
        return Err(Error::try_message(
            ErrorKind::Type,
            "Reader token requires characters",
        ));
    }
    chars.reverse();
    Ok(chars)
}

pub(crate) fn call(vm: &mut Vm, name: &str, a: &[Value]) -> Result<Action> {
    let count = match name {
        "%port-token-start" => 7,
        "%port-token-step" => 2,
        _ => 1,
    };
    if a.len() != count {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Reader token argument count",
        ));
    }
    if name == "%port-token-start" {
        let chars = initial_characters(vm, &a[1])?;
        let progress = Progress {
            size: vm.number(&a[2])?.as_index(65536)?,
            prefix: a[3].truth(),
            escapes: a[4].truth(),
            escape: u8::from(a[5].truth()),
            scalar: Default::default(),
            bytes: vm.number(&a[6])?.as_index(vm.limits.source_bytes)?,
        };
        return Action::return_values([vm.heap.alloc(Object::ReaderToken(Token {
            owner: a[0].clone(),
            chars,
            progress,
        }))?]);
    }
    let (owner, mut progress, token_limit) = match vm.heap.get(&a[0])? {
        Object::ReaderToken(token) => (
            token.owner.clone(),
            token.progress,
            crate::reader::token_unit_limit(
                token.chars.first().copied(),
                token.chars.get(1).copied(),
            ),
        ),
        _ => return Err(Error::try_message(ErrorKind::Type, "Expected reader token")),
    };
    let value = match name {
        "%port-token-bytes" => vm.num(crate::Number::Exact(
            num_rational::BigRational::from_integer(progress.bytes.into()),
        ))?,
        "%port-token-result" => {
            let text = match vm.heap.get(&a[0])? {
                Object::ReaderToken(token) => {
                    crate::reader::port_text(token.chars.iter().copied(), &vm.cancellation)?.0
                }
                _ => unreachable!(),
            };
            return atom(vm, owner, &text);
        }
        "%port-token-step" => {
            let character = match a[1] {
                Value::Character(c) => Some(c),
                _ if a[1] == vm.eof => None,
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::Type,
                        "Expected character or EOF",
                    ));
                }
            };
            let delimiter = character.is_none_or(|c| {
                crate::unicode::whitespace(c)
                    || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | '#')
            });
            if progress.escape == 0
                && delimiter
                && !(character == Some('#') && progress.prefix && progress.size % 2 == 0)
            {
                return Action::return_values([Value::Boolean(true)]);
            }
            let Some(c) = character else {
                let message = if progress.escape == 2 {
                    "Unclosed inline hex escape"
                } else {
                    "Expected inline identifier hex escape"
                };
                return crate::ports::lexical_failure(vm, owner, message);
            };
            vm.charge(1)?;
            crate::ports::consume_reader_character(vm, &owner, c)?;
            progress.bytes = progress.bytes.saturating_add(c.len_utf8());
            progress.size = progress.size.saturating_add(c.len_utf16());
            if progress.bytes > vm.limits.source_bytes {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Port reader source size limit exceeded",
                ));
            }
            let allowed = if progress.escape == 2 {
                crate::reader::MAX_IDENTIFIER_TOKEN
            } else {
                token_limit
            };
            if progress.escape != 1 && progress.size > allowed {
                return Err(Error::try_message(
                    ErrorKind::Restriction,
                    "Port reader token size limit exceeded",
                ));
            }
            match progress.escape {
                1 if c == 'x' => {
                    progress.scalar = Default::default();
                    progress.escape = 2;
                }
                2 if c == ';' && progress.scalar.finish().is_some() => {
                    progress.escape = 0;
                    progress.prefix = false;
                }
                2 if progress.scalar.push(c) => {}
                1 | 2 => {
                    let message = if progress.escape == 1 {
                        "Expected inline identifier hex escape"
                    } else if c == ';' {
                        "Invalid Unicode scalar"
                    } else {
                        "Invalid Unicode escape"
                    };
                    return crate::ports::lexical_failure(vm, owner, message);
                }
                _ => {
                    progress.prefix &= if progress.size % 2 == 0 {
                        matches!(
                            c,
                            'e' | 'E' | 'i' | 'I' | 'b' | 'B' | 'o' | 'O' | 'd' | 'D' | 'x' | 'X'
                        )
                    } else {
                        c == '#'
                    };
                    progress.escape = u8::from(progress.escapes && c == '\\');
                }
            }
            vm.heap.append_reader_token(&a[0], c, progress)?;
            Value::Boolean(false)
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown reader token operation",
            ));
        }
    };
    Action::return_values([value])
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use crate::{Cancellation, Limits};
    use alloc::vec;

    fn one(action: Action) -> Value {
        match action {
            Action::Return(mut values) if values.len() == 1 => values.pop().unwrap(),
            _ => panic!("expected one Scheme value"),
        }
    }

    fn expect_symbol(value: Value, name: &str) {
        assert!(matches!(value, Value::Symbol(actual) if actual.as_ref() == name));
    }

    #[test]
    fn port_objects_token_prefix_preserves_order_and_error_precedence() {
        let mut vm = Vm::default();
        let list = vm
            .list(
                &[Value::Character('中'), Value::Character('λ')],
                Value::Nil,
                true,
            )
            .unwrap();
        assert_eq!(initial_characters(&vm, &list).unwrap(), ['λ', '中']);
        let improper = vm
            .list(&[Value::Boolean(false)], Value::Boolean(true), true)
            .unwrap();
        let error = initial_characters(&vm, &improper).unwrap_err();
        assert_eq!(error.message.as_str(), "Expected pair");
        let invalid = vm.list(&[Value::Boolean(false)], Value::Nil, true).unwrap();
        assert_eq!(
            initial_characters(&vm, &invalid)
                .unwrap_err()
                .message
                .as_str(),
            "Reader token requires characters"
        );
    }

    #[test]
    fn long_token_result_can_cancel_and_retry() {
        let mut vm = Vm::new(Limits::default()).unwrap();
        let name = "λ".repeat(8192);
        let token = Token {
            owner: Value::Nil,
            chars: name.chars().collect(),
            progress: Progress {
                size: 8192,
                bytes: name.len(),
                prefix: false,
                escapes: false,
                escape: 0,
                scalar: Default::default(),
            },
        };
        let token = vm.heap.alloc(Object::ReaderToken(token)).unwrap();
        for poll in [8, 48] {
            vm.cancellation = Cancellation::after_polls(poll).0;
            assert!(
                matches!(call(&mut vm, "%port-token-result", core::slice::from_ref(&token)), Err(e) if e.kind == ErrorKind::Cancelled)
            );
        }
        vm.cancellation = Cancellation::default();
        expect_symbol(
            one(call(&mut vm, "%port-token-result", &[token]).unwrap()),
            &name,
        );
    }

    #[test]
    fn long_atom_parser_can_cancel_and_retry() {
        let mut vm = Vm::new(Limits::default()).unwrap();
        let name = "λ".repeat(8192);
        vm.cancellation = Cancellation::after_polls(8).0;
        assert!(
            matches!(atom(&mut vm, Value::Nil, &name), Err(e) if e.kind == ErrorKind::Cancelled)
        );
        vm.cancellation = Cancellation::default();
        expect_symbol(one(atom(&mut vm, Value::Nil, &name).unwrap()), &name);
    }

    #[test]
    fn buffered_read_preserves_position_on_cancel() {
        let mut vm = Vm::new(Limits::default()).unwrap();
        crate::ports::reset(&mut vm).unwrap();
        let name = "λ".repeat(8192);
        let input = vm
            .heap
            .alloc(Object::String(
                alloc::format!("{name} #f").chars().collect(),
                false,
            ))
            .unwrap();
        let port = one(crate::ports::call(&mut vm, "open-string-input-port", vec![input]).unwrap());
        vm.cancellation = Cancellation::after_polls(8).0;
        assert!(
            matches!(crate::ports::call(&mut vm, "get-datum", vec![port.clone()]), Err(e) if e.kind == ErrorKind::Cancelled)
        );
        assert_eq!(crate::ports::port_ref(&vm, &port).unwrap().position, 0);
        vm.cancellation = Cancellation::default();
        expect_symbol(
            one(crate::ports::call(&mut vm, "read", vec![port.clone()]).unwrap()),
            &name,
        );
        assert_eq!(
            one(crate::ports::call(&mut vm, "get-datum", vec![port]).unwrap()),
            Value::Boolean(false)
        );
    }
}
