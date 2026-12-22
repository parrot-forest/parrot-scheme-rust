use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::{Bundle, Vm, return_bundle},
};
use alloc::{string::String, vec::Vec};
use triomphe::Arc;

pub(crate) struct Definition {
    pub name: &'static str,
    parent: &'static str,
    constructor: &'static str,
    predicate: &'static str,
    accessors: &'static [&'static str],
}
pub(crate) const DEFINITIONS: &[Definition] = &[
    Definition {
        name: "&condition",
        parent: "",
        constructor: "%make-condition",
        predicate: "condition?",
        accessors: &[],
    },
    Definition {
        name: "&message",
        parent: "&condition",
        constructor: "make-message-condition",
        predicate: "message-condition?",
        accessors: &["condition-message"],
    },
    Definition {
        name: "&warning",
        parent: "&condition",
        constructor: "make-warning",
        predicate: "warning?",
        accessors: &[],
    },
    Definition {
        name: "&serious",
        parent: "&condition",
        constructor: "make-serious-condition",
        predicate: "serious-condition?",
        accessors: &[],
    },
    Definition {
        name: "&error",
        parent: "&serious",
        constructor: "make-error",
        predicate: "error?",
        accessors: &[],
    },
    Definition {
        name: "&violation",
        parent: "&serious",
        constructor: "make-violation",
        predicate: "violation?",
        accessors: &[],
    },
    Definition {
        name: "&assertion",
        parent: "&violation",
        constructor: "make-assertion-violation",
        predicate: "assertion-violation?",
        accessors: &[],
    },
    Definition {
        name: "&irritants",
        parent: "&condition",
        constructor: "make-irritants-condition",
        predicate: "irritants-condition?",
        accessors: &["condition-irritants"],
    },
    Definition {
        name: "&who",
        parent: "&condition",
        constructor: "make-who-condition",
        predicate: "who-condition?",
        accessors: &["condition-who"],
    },
    Definition {
        name: "&non-continuable",
        parent: "&violation",
        constructor: "make-non-continuable-violation",
        predicate: "non-continuable-violation?",
        accessors: &[],
    },
    Definition {
        name: "&implementation-restriction",
        parent: "&violation",
        constructor: "make-implementation-restriction-violation",
        predicate: "implementation-restriction-violation?",
        accessors: &[],
    },
    Definition {
        name: "&lexical",
        parent: "&violation",
        constructor: "make-lexical-violation",
        predicate: "lexical-violation?",
        accessors: &[],
    },
    Definition {
        name: "&no-infinities",
        parent: "&implementation-restriction",
        constructor: "make-no-infinities-violation",
        predicate: "no-infinities-violation?",
        accessors: &[],
    },
    Definition {
        name: "&no-nans",
        parent: "&implementation-restriction",
        constructor: "make-no-nans-violation",
        predicate: "no-nans-violation?",
        accessors: &[],
    },
    Definition {
        name: "&syntax",
        parent: "&violation",
        constructor: "make-syntax-violation",
        predicate: "syntax-violation?",
        accessors: &["syntax-violation-form", "syntax-violation-subform"],
    },
    Definition {
        name: "&undefined",
        parent: "&violation",
        constructor: "make-undefined-violation",
        predicate: "undefined-violation?",
        accessors: &[],
    },
    Definition {
        name: "&i/o",
        parent: "&error",
        constructor: "make-i/o-error",
        predicate: "i/o-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-read",
        parent: "&i/o",
        constructor: "make-i/o-read-error",
        predicate: "i/o-read-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-write",
        parent: "&i/o",
        constructor: "make-i/o-write-error",
        predicate: "i/o-write-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-invalid-position",
        parent: "&i/o",
        constructor: "make-i/o-invalid-position-error",
        predicate: "i/o-invalid-position-error?",
        accessors: &["i/o-error-position"],
    },
    Definition {
        name: "&i/o-filename",
        parent: "&i/o",
        constructor: "make-i/o-filename-error",
        predicate: "i/o-filename-error?",
        accessors: &["i/o-error-filename"],
    },
    Definition {
        name: "&i/o-file-protection",
        parent: "&i/o-filename",
        constructor: "make-i/o-file-protection-error",
        predicate: "i/o-file-protection-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-file-is-read-only",
        parent: "&i/o-file-protection",
        constructor: "make-i/o-file-is-read-only-error",
        predicate: "i/o-file-is-read-only-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-file-already-exists",
        parent: "&i/o-filename",
        constructor: "make-i/o-file-already-exists-error",
        predicate: "i/o-file-already-exists-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-file-does-not-exist",
        parent: "&i/o-filename",
        constructor: "make-i/o-file-does-not-exist-error",
        predicate: "i/o-file-does-not-exist-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-port",
        parent: "&i/o",
        constructor: "make-i/o-port-error",
        predicate: "i/o-port-error?",
        accessors: &["i/o-error-port"],
    },
    Definition {
        name: "&i/o-decoding",
        parent: "&i/o-port",
        constructor: "make-i/o-decoding-error",
        predicate: "i/o-decoding-error?",
        accessors: &[],
    },
    Definition {
        name: "&i/o-encoding",
        parent: "&i/o-port",
        constructor: "make-i/o-encoding-error",
        predicate: "i/o-encoding-error?",
        accessors: &["i/o-encoding-error-char"],
    },
];
fn definition(name: &str) -> &'static Definition {
    DEFINITIONS
        .iter()
        .find(|d| d.name == name)
        .expect("standard condition type")
}
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    ["condition", "simple-conditions"]
        .into_iter()
        .chain(DEFINITIONS.iter().flat_map(|d| {
            [d.constructor, d.predicate]
                .into_iter()
                .chain(d.accessors.iter().copied())
        }))
}
fn field_count(name: &str) -> usize {
    let d = definition(name);
    d.accessors.len()
        + if d.parent.is_empty() {
            0
        } else {
            field_count(d.parent)
        }
}
pub(crate) fn components<'a>(vm: &'a Vm, value: &'a Value) -> Result<&'a [Value]> {
    crate::records::condition_components(vm, value)
        .ok_or_else(|| Error::try_message(ErrorKind::Assertion, "Expected condition"))
}

fn field<'a>(vm: &'a Vm, parts: &[Value], rtd: &Value, index: usize) -> Option<&'a Value> {
    parts
        .iter()
        .find_map(|part| match vm.heap.get_optional(part) {
            Some(Object::Record(actual, fields)) if crate::records::accepts(vm, rtd, actual) => {
                fields.get(index)
            }
            _ => None,
        })
}

pub(crate) fn message_string<'a>(vm: &'a Vm, condition: &Value) -> Option<(&'a Value, &'a [char])> {
    let parts = crate::records::condition_components(vm, condition)?;
    let rtd = vm
        .control
        .condition_types
        .get("&message")
        .or_else(|| vm.shared.as_deref().and_then(|s| s.condition_types.get("&message")))?;
    let value = field(vm, parts, rtd, 0)?;
    match vm.heap.get_optional(value) {
        Some(Object::String(chars, _)) => Some((value, chars)),
        _ => None,
    }
}
pub(crate) fn condition_type_optional<'a>(vm: &'a Vm, name: &str) -> Option<&'a Value> {
    vm.control
        .condition_types
        .get(name)
        .or_else(|| vm.shared.as_deref().and_then(|s| s.condition_types.get(name)))
}
fn condition_type<'a>(vm: &'a Vm, name: &str) -> Result<&'a Value> {
    condition_type_optional(vm, name)
        .ok_or_else(|| Error::try_message(ErrorKind::State, "Unknown condition type"))
}

fn shared_name(text: &str) -> Result<crate::heap::SymbolName> {
    Arc::try_from_header_and_str((), text)
        .map(|name| crate::heap::SymbolName::Shared(name.into()))
        .map_err(|_| Error::allocation_failed("Condition type name allocation failed"))
}

pub(crate) fn initialize(vm: &mut Vm) -> Result<()> {
    const PREFIX: &str = "parrot:r6rs:";
    // Reuse the UID scratch space across all built-in types.
    let mut uid = String::new();
    uid.try_reserve_exact(
        PREFIX.len() + DEFINITIONS.iter().map(|d| d.name.len()).max().unwrap_or(0),
    )
    .map_err(|_| Error::allocation_failed("Condition UID allocation failed"))?;
    uid.push_str(PREFIX);
    for d in DEFINITIONS {
        let parent = if d.parent.is_empty() {
            None
        } else {
            Some(condition_type(vm, d.parent)?.clone())
        };
        let mut fields = Vec::new();
        fields
            .try_reserve_exact(d.accessors.len())
            .map_err(|_| Error::allocation_failed("Condition fields allocation failed"))?;
        for name in d.accessors {
            fields.push((shared_name(name.rsplit('-').next().unwrap())?, false));
        }
        uid.truncate(PREFIX.len());
        uid.push_str(d.name);
        let mut key = String::new();
        key.try_reserve_exact(d.name.len())
            .map_err(|_| Error::allocation_failed("Condition type key allocation failed"))?;
        key.push_str(d.name);
        let rtd = crate::records::make_type(
            vm,
            crate::records::RecordType {
                name: shared_name(d.name)?,
                parent,
                uid: Some(shared_name(&uid)?),
                sealed: false,
                opaque: false,
                declared_opaque: false,
                depth: 1,
                field_name_bytes: fields.iter().map(|(name, _)| name.len()).sum(),
                fields,
                offset: 0,
            },
        )?;
        vm.control.condition_types.try_set_with_hint(
            key,
            rtd.clone(),
            DEFINITIONS.len(),
            "Condition type table allocation failed",
        )?;
        vm.heap.set_binding(&vm.global, d.name, Some(rtd))?;
    }
    // Standard condition descriptors do not occupy the user nongenerative registry.
    vm.control.record_uids = Default::default();
    Ok(())
}
pub(crate) fn simple_conditions(vm: &mut Vm, args: &[Value]) -> Result<crate::primitives::Action> {
    use crate::primitives::sequence_list::{SequenceList, Source};
    check_count(args, 1)?;
    SequenceList::start(vm, Source::Condition, args[0].clone())
}

pub(crate) fn call(vm: &mut Vm, name: &str, args: &Bundle) -> Result<Action> {
    if name == "condition" {
        let mut parts = Vec::new();
        let outcome = (|| {
            for value in args {
                let next = components(vm, value)?;
                if parts.len().saturating_add(next.len()) > 65536 {
                    return Err(Error::try_message(
                        ErrorKind::Restriction,
                        "Compound condition limit exceeded",
                    ));
                }
                parts.try_reserve(next.len()).map_err(|_| {
                    Error::allocation_failed("Condition components allocation failed")
                })?;
                parts.extend_from_slice(next);
            }
            if parts.len() > vm.limits.stack_values {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Compound condition limit exceeded",
                ));
            }
            // Preserve validation order. Once validation succeeds, reserve the
            // result before publishing so a failed return cannot orphan it.
            let mut result = return_bundle([Value::Unspecified])?;
            result[0] = vm.compound_condition(core::mem::take(&mut parts))?;
            Ok(Action::Return(result))
        })();
        vm.retire_condition_values(parts);
        return outcome;
    }
    for d in DEFINITIONS {
        if name == d.constructor {
            check_count(args, field_count(d.name))?;
            let mut fields = Vec::new();
            fields
                .try_reserve_exact(args.len())
                .map_err(|_| Error::allocation_failed("Condition fields allocation failed"))?;
            fields.extend_from_slice(args);
            let mut result = return_bundle([Value::Unspecified])?;
            result[0] = vm.condition(d.name, fields)?;
            return Ok(Action::Return(result));
        }
        if name == d.predicate {
            check_count(args, 1)?;
            if d.name == "&condition" {
                return Action::return_values([Value::Boolean(components(vm, &args[0]).is_ok())]);
            }
            let rtd = condition_type(vm, d.name)?;
            let yes = components(vm, &args[0]).unwrap_or_default().iter().any(|p| matches!(vm.heap.get(p), Ok(Object::Record(actual, _)) if crate::records::accepts(vm, rtd, actual)));
            return Action::return_values([Value::Boolean(yes)]);
        }
        if let Some(index) = d.accessors.iter().position(|a| *a == name) {
            check_count(args, 1)?;
            let parts = crate::records::condition_components(vm, &args[0])
                .ok_or_else(|| Error::try_message(ErrorKind::Assertion, "Expected condition"))?;
            if let Some(value) = field(
                vm,
                parts,
                condition_type(vm, d.name)?,
                field_count(d.name) - d.accessors.len() + index,
            ) {
                return Action::return_values([value.clone()]);
            }
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Condition has no matching component",
            ));
        }
    }
    Err(Error::try_message(
        ErrorKind::Unsupported,
        "Unknown condition procedure",
    ))
}
fn check_count(args: &[Value], count: usize) -> Result<()> {
    if args.len() == count {
        Ok(())
    } else {
        Err(Error::try_message(
            ErrorKind::Arity,
            "Condition procedure arity mismatch",
        ))
    }
}
impl Vm {
    pub(crate) fn compound_condition(&mut self, parts: Bundle) -> Result<Value> {
        let mut object = Object::Condition(parts);
        let outcome = self.heap.alloc_retained(&mut object);
        if let Object::Condition(parts) = object {
            self.retire_condition_values(parts);
        }
        outcome
    }
    pub(crate) fn condition(&mut self, kind: &str, mut fields: Vec<Value>) -> Result<Value> {
        let outcome = (|| {
            let rtd = condition_type(self, kind)?.clone();
            let mut object = Object::Record(rtd, core::mem::take(&mut fields));
            let outcome = self.heap.alloc_retained(&mut object);
            if let Object::Record(_, retained) = object {
                fields = retained;
            }
            outcome
        })();
        self.retire_condition_values(fields);
        outcome
    }
    pub(crate) fn failure_condition(
        &mut self,
        kind: &str,
        message: &str,
        who: Option<Value>,
        irritants: &[Value],
    ) -> Result<Value> {
        let mut chars = Vec::new();
        chars
            .try_reserve_exact(message.chars().count())
            .map_err(|_| Error::allocation_failed("Condition message allocation failed"))?;
        chars.extend(message.chars());
        self.failure_condition_chars(kind, chars, who, irritants)
    }

    pub(crate) fn failure_condition_chars(
        &mut self,
        kind: &str,
        message: Vec<char>,
        who: Option<Value>,
        irritants: &[Value],
    ) -> Result<Value> {
        let tail = self.list(irritants, Value::Nil, false)?;
        self.finish_failure_condition(kind, message, who, tail)
    }

    pub(crate) fn finish_failure_condition(
        &mut self,
        kind: &str,
        message: Vec<char>,
        who: Option<Value>,
        irritants: Value,
    ) -> Result<Value> {
        let category = self.condition(
            kind,
            if kind == "&syntax" {
                return_bundle([Value::Boolean(false), Value::Boolean(false)])?
            } else {
                Vec::new()
            },
        )?;
        let text = self.heap.alloc(Object::String(message, false))?;
        let text = self.condition("&message", return_bundle([text])?)?;
        let irritants = self.condition("&irritants", return_bundle([irritants])?)?;
        let parts = if let Some(who) = who {
            let who = self.condition("&who", return_bundle([who])?)?;
            return_bundle([category, text, irritants, who])?
        } else {
            return_bundle([category, text, irritants])?
        };
        self.compound_condition(parts)
    }
}
