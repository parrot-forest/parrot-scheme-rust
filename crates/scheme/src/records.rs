use crate::heap::SymbolName;
use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::{Bundle, Vm},
};
use crate::{
    gc_work::{RootPage, TraceSink},
    native_work::PendingWork,
    vm::list_spine::{CHUNK, ListSpine},
};
use alloc::vec::Vec;

pub(crate) mod uid;

const MAX_RECORD_DEPTH: usize = 128;

pub(crate) const NAMES: &[&str] = &[
    "make-record-type-descriptor",
    "record-type-descriptor?",
    "make-record-constructor-descriptor",
    "record-predicate",
    "record-accessor",
    "record-mutator",
    "record?",
    "record-rtd",
    "record-type-name",
    "record-type-parent",
    "record-type-uid",
    "record-type-generative?",
    "record-type-sealed?",
    "record-type-opaque?",
    "record-type-field-names",
    "record-field-mutable?",
    "condition-predicate",
    "condition-accessor",
];
pub(crate) const INTERNAL: &[&str] = &[
    "%make-syntactic-constructor-descriptor",
    "%record-require-rtd",
    "%record-require-cd",
    "%record-require-protocol",
    "%rcd-rtd",
    "%rcd-parent",
    "%rcd-protocol",
    "%rtd-total",
    "%rtd-own",
    "%make-record",
    "%condition-type",
    "%condition-component",
    "%standard-failure",
];
#[derive(Clone, Debug)]
pub(crate) struct RecordType {
    pub name: SymbolName,
    pub parent: Option<Value>,
    pub uid: Option<SymbolName>,
    pub sealed: bool,
    pub opaque: bool,
    pub declared_opaque: bool,
    pub depth: usize,
    pub fields: Vec<(SymbolName, bool)>,
    pub field_name_bytes: usize,
    pub offset: usize,
}
impl RecordType {
    pub fn total(&self) -> usize {
        self.offset + self.fields.len()
    }
    pub fn bytes(&self) -> usize {
        self.name.len()
            + self.uid.as_ref().map_or(0, |s| s.len())
            + self.field_name_bytes
            + self.fields.len() * core::mem::size_of::<(SymbolName, bool)>()
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Native {
    Predicate(Value),
    Accessor(Value, usize),
    Mutator(Value, usize),
    ConditionPredicate(Value),
    ConditionAccessor(Value, Value),
}
impl Native {
    pub fn roots(&self, roots: &mut impl crate::gc_work::TraceSink<Value>) {
        match self {
            Self::Predicate(rtd)
            | Self::Accessor(rtd, _)
            | Self::Mutator(rtd, _)
            | Self::ConditionPredicate(rtd) => roots.push(rtd.clone()),
            Self::ConditionAccessor(rtd, proc) => {
                roots.push(rtd.clone());
                roots.push(proc.clone());
            }
        }
    }
    pub(crate) fn visit_values(&self, mut f: impl FnMut(&Value)) {
        match self {
            Self::Predicate(rtd)
            | Self::Accessor(rtd, _)
            | Self::Mutator(rtd, _)
            | Self::ConditionPredicate(rtd) => f(rtd),
            Self::ConditionAccessor(rtd, proc) => {
                f(rtd);
                f(proc);
            }
        }
    }
    pub(crate) fn remap_values(&mut self, mut f: impl FnMut(&mut Value)) {
        match self {
            Self::Predicate(rtd)
            | Self::Accessor(rtd, _)
            | Self::Mutator(rtd, _)
            | Self::ConditionPredicate(rtd) => f(rtd),
            Self::ConditionAccessor(rtd, proc) => {
                f(rtd);
                f(proc);
            }
        }
    }
    pub fn call(&self, vm: &mut Vm, args: &[Value]) -> Result<Action> {
        count(
            args,
            if matches!(self, Self::Mutator(..)) {
                2
            } else {
                1
            },
        )?;
        let result = match self {
            Self::Predicate(rtd) => Value::Boolean(matches!(vm.heap.get_optional(&args[0]), Some(Object::Record(actual,_)) if accepts(vm,rtd,actual))),
            Self::Accessor(rtd,index) | Self::Mutator(rtd,index) => {
                let Some(Object::Record(actual, fields)) = vm.heap.get_optional(&args[0]) else {
                    return Err(assertion("Expected record"));
                };
                if !accepts(vm, rtd, actual) { return Err(assertion("Record has incompatible type")); }
                if matches!(self, Self::Mutator(..)) {
                    let result = Action::return_values([Value::Unspecified])?;
                    vm.heap.set_record_field(&args[0], *index, args[1].clone())?;
                    return Ok(result);
                }
                fields[*index].clone()
            }
            Self::ConditionPredicate(rtd) => Value::Boolean(condition_components(vm,&args[0]).unwrap_or_default().iter().any(|value| matches!(vm.heap.get_optional(value), Some(Object::Record(actual,_)) if accepts(vm,rtd,actual)))),
            Self::ConditionAccessor(rtd,proc) => {
                let component = component(vm,rtd,&args[0])?;
                return Ok(Action::Apply(proc.clone(), crate::vm::return_bundle([component])?));
            }
        };
        Action::return_values([result])
    }
}
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn count(args: &[Value], expected: usize) -> Result<()> {
    if args.len() == expected {
        Ok(())
    } else {
        Err(Error::try_message(
            ErrorKind::Arity,
            "Record procedure arity mismatch",
        ))
    }
}
pub(crate) fn descriptor<'a>(vm: &'a Vm, rtd: &Value) -> Result<&'a RecordType> {
    match vm.heap.get(rtd) {
        Ok(Object::RecordType(t)) => Ok(t),
        _ => Err(assertion("Expected record type descriptor")),
    }
}
pub(crate) fn accepts(vm: &Vm, rtd: &Value, actual: &Value) -> bool {
    let mut actual = actual.clone();
    loop {
        if &actual == rtd {
            return true;
        }
        let Ok(t) = descriptor(vm, &actual) else {
            return false;
        };
        let Some(parent) = &t.parent else {
            return false;
        };
        actual = parent.clone();
    }
}
pub(crate) fn condition_components<'a>(vm: &'a Vm, value: &'a Value) -> Option<&'a [Value]> {
    match vm.heap.get_optional(value) {
        Some(Object::Condition(parts)) => Some(parts),
        Some(Object::Record(rtd, _))
            if crate::conditions::condition_type_optional(vm, "&condition")
                .is_some_and(|base| accepts(vm, base, rtd)) =>
        {
            Some(core::slice::from_ref(value))
        }
        _ => None,
    }
}
pub(crate) fn component(vm: &Vm, rtd: &Value, value: &Value) -> Result<Value> {
    let parts = condition_components(vm, value).ok_or_else(|| assertion("Expected condition"))?;
    for part in parts {
        if let Object::Record(actual, _) = vm.heap.get(part)? {
            if accepts(vm, rtd, actual) {
                return Ok(part.clone());
            }
        }
    }
    Err(assertion("Condition has no matching component"))
}

fn boolean(value: &Value) -> Result<bool> {
    if let Value::Boolean(b) = value {
        Ok(*b)
    } else {
        Err(assertion("Expected boolean"))
    }
}
fn symbol(value: &Value) -> Result<SymbolName> {
    if let Value::Symbol(name) = value {
        Ok(name.clone())
    } else {
        Err(assertion("Expected symbol"))
    }
}
enum Resolution {
    Pending,
    Published(Value),
    Existing(Value),
}

fn resolve_type(vm: &mut Vm, t: &mut RecordType, search: &mut uid::Search) -> Result<Resolution> {
    if let Some(parent) = &t.parent {
        let parent = descriptor(vm, parent)?;
        if parent.sealed {
            return Err(assertion("Cannot extend sealed record type"));
        }
        t.offset = parent.total();
        t.depth = parent.depth + 1;
        t.opaque |= parent.opaque;
    }
    let mut vacant = None;
    if let Some(uid) = &t.uid {
        let existing = match search.advance(&vm.control.record_uids, uid) {
            None => return Ok(Resolution::Pending),
            Some(uid::Position::Found(value)) => Some(value),
            Some(uid::Position::Vacant(page, index)) => {
                vacant = Some((page, index));
                uid.strip_prefix("parrot:r6rs:")
                    .and_then(|name| crate::conditions::condition_type_optional(vm, name))
                    .cloned()
            }
        };
        if let Some(existing) = existing {
            let old = descriptor(vm, &existing)?;
            if old.parent != t.parent
                || old.sealed != t.sealed
                || old.declared_opaque != t.declared_opaque
                || old.fields.len() != t.fields.len()
            {
                return Err(assertion("Incompatible nongenerative record declaration"));
            }
            return Ok(Resolution::Existing(existing));
        }
    }
    if t.depth > MAX_RECORD_DEPTH || t.total() > 65536 {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Record descriptor limit exceeded",
        ));
    }
    let insert = if let Some((page, index)) = vacant {
        Some((
            t.uid.as_ref().unwrap().clone(),
            vm.control.record_uids.reserve(page, index)?,
        ))
    } else {
        None
    };
    let fields = core::mem::take(&mut t.fields);
    let mut object = Object::RecordType(RecordType {
        fields,
        ..t.clone()
    });
    let outcome = vm.heap.alloc_retained(&mut object);
    if let Object::RecordType(retained) = object {
        t.fields = retained.fields;
    }
    let value = outcome?;
    if let Some((uid, slot)) = insert {
        vm.control.record_uids.commit(slot, (uid, value.clone()));
    }
    Ok(Resolution::Published(value))
}

const NAME_BYTES_PER_SLICE: usize = 4096;

#[derive(Default)]
pub(crate) struct FieldComparison {
    index: usize,
    offset: usize,
    different_name: bool,
}

impl FieldComparison {
    fn advance(&mut self, old: &RecordType, new: &RecordType) -> Result<bool> {
        let mut remaining = NAME_BYTES_PER_SLICE;
        for _ in 0..CHUNK {
            if self.index == old.fields.len() || remaining == 0 {
                break;
            }
            let (a, mutable) = &old.fields[self.index];
            let (b, other) = &new.fields[self.index];
            // Declaration errors take precedence over any earlier name mismatch.
            if mutable != other {
                return Err(assertion("Incompatible nongenerative record declaration"));
            }
            if !self.different_name && !SymbolName::ptr_eq(a, b) {
                if a.len() != b.len() {
                    self.different_name = true;
                } else {
                    let n = remaining.min(a.len() - self.offset);
                    let end = self.offset + n;
                    remaining -= n;
                    if a.as_bytes()[self.offset..end] != b.as_bytes()[self.offset..end] {
                        self.different_name = true;
                    } else if end < a.len() {
                        self.offset = end;
                        return Ok(false);
                    }
                }
            }
            self.index += 1;
            self.offset = 0;
        }
        if self.index != old.fields.len() {
            return Ok(false);
        }
        if self.different_name {
            return Err(assertion("Incompatible nongenerative record fields"));
        }
        Ok(true)
    }
}

pub(crate) fn make_type(vm: &mut Vm, mut t: RecordType) -> Result<Value> {
    let mut search = uid::Search::new(&vm.control.record_uids);
    let outcome = (|| loop {
        match resolve_type(vm, &mut t, &mut search)? {
            Resolution::Pending => vm.charge_work(0)?,
            Resolution::Published(value) => break Ok(value),
            Resolution::Existing(value) => {
                let old = descriptor(vm, &value)?;
                let mut comparison = FieldComparison::default();
                while !comparison.advance(old, &t)? {
                    vm.charge_work(0)?;
                }
                break Ok(value);
            }
        }
    })();
    vm.retire_record_fields(t.fields);
    outcome
}

// A single tag tracks both positions while a field list is being scanned.
// Keep the names alive until validation or retirement, including malformed tails.
#[derive(Default)]
pub(crate) enum FieldParts {
    #[default]
    Empty,
    First(SymbolName),
    Second {
        _name: SymbolName,
    },
    Both(SymbolName, SymbolName),
}

pub(crate) enum TypePhase {
    Read {
        cursor: Option<ListSpine>,
        parts: FieldParts,
    },
    Lookup {
        result: Bundle,
        search: uid::Search,
    },
    Compare {
        result: Bundle,
        comparison: FieldComparison,
    },
    Restart,
}

impl TypePhase {
    fn new() -> Self {
        Self::Read {
            cursor: None,
            parts: FieldParts::Empty,
        }
    }
}

pub(crate) enum RecordWork {
    Type {
        source: Value,
        descriptor: RecordType,
        phase: TypePhase,
    },
    Instance {
        rtd: Value,
        spine: ListSpine,
        fields: Bundle,
        restarting: bool,
    },
    Names {
        rtd: Value,
        fields: Bundle,
    },
}

impl RecordWork {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Type { .. } => "make-record-type-descriptor",
            Self::Instance { .. } => "%make-record",
            Self::Names { .. } => "record-type-field-names",
        }
    }

    pub(crate) fn retire_step(&mut self) -> bool {
        match self {
            Self::Type { descriptor, .. } => {
                crate::native_work::retire_vector(&mut descriptor.fields)
            }
            Self::Instance { fields, .. } | Self::Names { fields, .. } => {
                crate::native_work::retire_vector(fields)
            }
        }
    }

    fn fixed_roots(&self, sink: &mut impl TraceSink<Value>) {
        match self {
            Self::Type {
                source,
                descriptor,
                phase,
            } => {
                sink.push(source.clone());
                if let Some(parent) = &descriptor.parent {
                    sink.push(parent.clone());
                }
                match phase {
                    TypePhase::Read {
                        cursor: Some(cursor),
                        ..
                    } => cursor.roots(sink),
                    TypePhase::Compare { result, .. } => sink.push(result[0].clone()),
                    _ => {}
                }
            }
            Self::Instance { rtd, spine, .. } => {
                sink.push(rtd.clone());
                spine.roots(sink);
            }
            Self::Names { rtd, .. } => sink.push(rtd.clone()),
        }
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(&self, page: &mut RootPage<'_, T>) {
        self.fixed_roots(page);
        // Descriptor and name buffers contain symbols only.
        if let Self::Instance { fields, .. } = self {
            page.slice(fields);
        }
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl TraceSink<Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        self.fixed_roots(roots);
        if let Self::Instance { fields, .. } = self {
            scan.copy(roots, fields)?;
        }
        Ok(())
    }

    pub(crate) fn restart_vector(&mut self, target: &Value) {
        if matches!(self, Self::Type { source, .. } if source == target) {
            self.restart();
        }
    }

    pub(crate) fn restart(&mut self) {
        match self {
            Self::Type { phase, .. } => {
                *phase = TypePhase::Restart;
            }
            Self::Instance {
                spine,
                fields,
                restarting,
                ..
            } => {
                spine.restart_after_cdr_write();
                *restarting = !fields.is_empty();
            }
            Self::Names { .. } => {}
        }
    }

    fn publish(vm: &mut Vm, ty: &mut RecordType, phase: &mut TypePhase) -> Result<Option<Bundle>> {
        let TypePhase::Lookup { result, search } = phase else {
            unreachable!()
        };
        match resolve_type(vm, ty, search)? {
            Resolution::Pending => Ok(None),
            Resolution::Published(value) => {
                result[0] = value;
                Ok(Some(core::mem::take(result)))
            }
            Resolution::Existing(value) => {
                result[0] = value;
                *phase = TypePhase::Compare {
                    result: core::mem::take(result),
                    comparison: FieldComparison::default(),
                };
                Ok(None)
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Bundle>> {
        vm.charge_work(0)?;
        match self {
            Self::Type {
                source,
                descriptor: ty,
                phase,
            } => {
                let (cursor, parts) = match phase {
                    TypePhase::Restart => {
                        ty.fields.truncate(ty.fields.len().saturating_sub(CHUNK));
                        if ty.fields.is_empty() {
                            ty.field_name_bytes = 0;
                            *phase = TypePhase::new();
                        }
                        return Ok(None);
                    }
                    TypePhase::Lookup { .. } => return Self::publish(vm, ty, phase),
                    TypePhase::Compare { result, comparison } => {
                        return if comparison.advance(descriptor(vm, &result[0])?, ty)? {
                            Ok(Some(core::mem::take(result)))
                        } else {
                            Ok(None)
                        };
                    }
                    TypePhase::Read { cursor, parts } => (cursor, parts),
                };
                let Object::Vector(input, _) = vm.heap.get(source)? else {
                    return Err(assertion("Expected record field vector"));
                };
                let mut remaining = CHUNK;
                while let Some(spec) = input.get(ty.fields.len()) {
                    if remaining == 0 {
                        return Ok(None);
                    }
                    let walk = cursor.get_or_insert_with(|| ListSpine::new(spec.clone()));
                    let mut index = walk.length();
                    // Traverse even malformed tails for cycle, budget and error order.
                    // Only the first two elements can contribute to a valid field.
                    if !walk.visit_limited(vm, &mut remaining, |value| {
                        if let Value::Symbol(name) = value {
                            if index == 0 {
                                *parts = FieldParts::First(name.clone());
                            } else if index == 1 {
                                *parts = match core::mem::take(parts) {
                                    FieldParts::First(first) => {
                                        FieldParts::Both(first, name.clone())
                                    }
                                    _ => FieldParts::Second {
                                        _name: name.clone(),
                                    },
                                };
                            }
                        }
                        index += 1;
                        Ok(())
                    })? {
                        return Ok(None);
                    }
                    if walk.length() != 2 {
                        return Err(assertion("Invalid record field"));
                    }
                    let qualifier = match &*parts {
                        FieldParts::First(first) | FieldParts::Both(first, _) => first,
                        FieldParts::Empty | FieldParts::Second { .. } => {
                            return Err(assertion("Expected symbol"));
                        }
                    };
                    let mutable = match qualifier.as_ref() {
                        "mutable" => true,
                        "immutable" => false,
                        _ => return Err(assertion("Invalid field mutability")),
                    };
                    let FieldParts::Both(_, name) = core::mem::take(parts) else {
                        return Err(assertion("Expected symbol"));
                    };
                    ty.field_name_bytes =
                        ty.field_name_bytes.checked_add(name.len()).ok_or_else(|| {
                            Error::allocation_failed("Record field name size overflow")
                        })?;
                    ty.fields.push((name, mutable));
                    *cursor = None;
                }
                // Reserve delivery before a fresh UID becomes visible.
                *phase = TypePhase::Lookup {
                    result: crate::vm::return_bundle([Value::Unspecified])?,
                    search: uid::Search::new(&vm.control.record_uids),
                };
                Self::publish(vm, ty, phase)
            }
            Self::Instance {
                rtd,
                spine,
                fields,
                restarting,
            } => {
                if *restarting {
                    fields.truncate(fields.len().saturating_sub(CHUNK));
                    *restarting = !fields.is_empty();
                    return Ok(None);
                }
                if !spine.append_chunk(vm, fields)? {
                    return Ok(None);
                }
                if fields.len() != descriptor(vm, rtd)?.total() {
                    return Err(assertion("Record constructor field count mismatch"));
                }
                let mut result = crate::vm::return_bundle([Value::Unspecified])?;
                let mut object = Object::Record(rtd.clone(), core::mem::take(fields));
                let outcome = vm.heap.alloc_retained(&mut object);
                if let Object::Record(_, retained) = object {
                    *fields = retained;
                }
                result[0] = outcome?;
                Ok(Some(result))
            }
            Self::Names { rtd, fields } => {
                let names = &descriptor(vm, rtd)?.fields;
                let start = fields.len();
                Extend::extend(
                    fields,
                    names[start..]
                        .iter()
                        .take(CHUNK)
                        .map(|(n, _)| Value::Symbol(n.clone())),
                );
                if fields.len() < names.len() {
                    return Ok(None);
                }
                let mut result = crate::vm::return_bundle([Value::Unspecified])?;
                result[0] = vm.heap.alloc_vector(fields, true)?;
                Ok(Some(result))
            }
        }
    }
}

fn make_rcd(
    vm: &mut Vm,
    rtd: Value,
    parent: Option<Value>,
    protocol: Option<Value>,
) -> Result<Value> {
    let expected_parent = descriptor(vm, &rtd)?.parent.clone();
    if let Some(proc) = &protocol {
        crate::primitives::check_procedure(vm, proc)?;
    }
    let parent = if let Some(parent) = parent {
        let Ok(Object::ConstructorDescriptor {
            rtd: parent_rtd,
            protocol: parent_protocol,
            ..
        }) = vm.heap.get(&parent)
        else {
            return Err(assertion("Expected parent constructor descriptor"));
        };
        if expected_parent.as_ref() != Some(parent_rtd)
            || (parent_protocol.is_some() && protocol.is_none())
        {
            return Err(assertion("Incompatible parent constructor protocol"));
        }
        Some(parent)
    } else if let Some(parent) = expected_parent {
        Some(default_parent_rcd(vm, parent)?)
    } else {
        None
    };
    alloc_rcd(vm, rtd, parent, protocol)
}

// The descriptor already owns its ancestors. Keep their heap indices while
// walking upward, then allocate in the same root-to-leaf order as before.
#[inline(never)]
fn default_parent_rcd(vm: &mut Vm, mut next: Value) -> Result<Value> {
    let mut ancestors = [0usize; MAX_RECORD_DEPTH - 1];
    let mut len = 0;
    loop {
        vm.charge_work(0)?;
        let Value::Object(index) = next else {
            return Err(assertion("Expected record type descriptor"));
        };
        let slot = ancestors.get_mut(len).ok_or_else(|| {
            Error::try_message(ErrorKind::Restriction, "Record descriptor limit exceeded")
        })?;
        *slot = index;
        len += 1;
        let Some(parent) = &descriptor(vm, &next)?.parent else {
            break;
        };
        next = parent.clone();
    }
    let mut parent = None;
    for &index in ancestors[..len].iter().rev() {
        vm.charge_work(0)?;
        parent = Some(alloc_rcd(vm, Value::Object(index), parent, None)?);
    }
    Ok(parent.expect("at least one ancestor"))
}

fn alloc_rcd(
    vm: &mut Vm,
    rtd: Value,
    parent: Option<Value>,
    protocol: Option<Value>,
) -> Result<Value> {
    vm.heap.alloc(Object::ConstructorDescriptor {
        rtd,
        parent,
        protocol,
    })
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, mut args: Bundle) -> Result<Action> {
    call_retained(vm, name, &mut args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &mut Bundle) -> Result<Action> {
    let value = match name {
        "make-record-type-descriptor" => {
            count(args, 6)?;
            let name = symbol(&args[0])?;
            let parent = if args[1] == Value::Boolean(false) {
                None
            } else {
                descriptor(vm, &args[1])?;
                Some(args[1].clone())
            };
            let uid = if args[2] == Value::Boolean(false) {
                None
            } else {
                Some(symbol(&args[2])?)
            };
            let sealed = boolean(&args[3])?;
            let opaque = boolean(&args[4])?;
            if let Some(parent) = &parent {
                if descriptor(vm, parent)?.sealed {
                    return Err(assertion("Cannot extend sealed record type"));
                }
            }
            let Ok(Object::Vector(input, _)) = vm.heap.get(&args[5]) else {
                return Err(assertion("Expected record field vector"));
            };
            let mut fields = Vec::new();
            fields
                .try_reserve_exact(input.len())
                .map_err(|_| Error::allocation_failed("Record fields allocation failed"))?;
            let work = RecordWork::Type {
                source: args[5].clone(),
                descriptor: RecordType {
                    name,
                    parent,
                    uid,
                    sealed,
                    opaque,
                    declared_opaque: opaque,
                    depth: 1,
                    fields,
                    field_name_bytes: 0,
                    offset: 0,
                },
                phase: TypePhase::new(),
            };
            return vm.start_native_work(PendingWork::Record(work), true);
        }
        "make-record-constructor-descriptor" | "%make-syntactic-constructor-descriptor" => {
            count(args, 3)?;
            make_rcd(
                vm,
                args[0].clone(),
                if args[1] == Value::Boolean(false) {
                    None
                } else {
                    Some(args[1].clone())
                },
                if args[2] == Value::Boolean(false) {
                    None
                } else {
                    Some(args[2].clone())
                },
            )?
        }
        "%record-require-rtd" | "%record-require-cd" | "%record-require-protocol" => {
            count(args, 1)?;
            match name {
                "%record-require-rtd" => {
                    descriptor(vm, &args[0])?;
                }
                "%record-require-cd" => {
                    if !matches!(
                        vm.heap.get(&args[0]),
                        Ok(Object::ConstructorDescriptor { .. })
                    ) {
                        return Err(assertion("Expected record constructor descriptor"));
                    }
                }
                _ => crate::primitives::check_procedure(vm, &args[0])?,
            }
            args[0].clone()
        }
        "record-type-descriptor?" => {
            count(args, 1)?;
            Value::Boolean(matches!(vm.heap.get(&args[0]), Ok(Object::RecordType(_))))
        }
        "record?" => {
            count(args, 1)?;
            Value::Boolean(
                matches!(vm.heap.get(&args[0]), Ok(Object::Record(rtd,_)) if !descriptor(vm,rtd)?.opaque),
            )
        }
        "record-rtd" => {
            count(args, 1)?;
            let Ok(Object::Record(rtd, _)) = vm.heap.get(&args[0]) else {
                return Err(assertion("Expected visible record"));
            };
            if descriptor(vm, rtd)?.opaque {
                return Err(assertion("Opaque record"));
            }
            rtd.clone()
        }
        "record-predicate" | "record-accessor" | "record-mutator" => {
            count(args, if name == "record-predicate" { 1 } else { 2 })?;
            let t = descriptor(vm, &args[0])?;
            let native = if name == "record-predicate" {
                Native::Predicate(args[0].clone())
            } else {
                let index = crate::primitives::collection_index(vm, &args[1])?;
                let Some((_, mutable)) = t.fields.get(index) else {
                    return Err(assertion("Record field index out of bounds"));
                };
                if name == "record-mutator" {
                    if !mutable {
                        return Err(assertion("Immutable record field"));
                    }
                    Native::Mutator(args[0].clone(), t.offset + index)
                } else {
                    Native::Accessor(args[0].clone(), t.offset + index)
                }
            };
            vm.heap.alloc(Object::Native(native))?
        }
        "%condition-type" | "condition-predicate" | "condition-accessor" => {
            count(args, if name == "condition-accessor" { 2 } else { 1 })?;
            if !accepts(
                vm,
                crate::conditions::condition_type_optional(vm, "&condition").unwrap(),
                &args[0],
            ) {
                return Err(assertion("Expected condition record type descriptor"));
            }
            if name == "%condition-type" {
                return Action::return_values([args[0].clone()]);
            }
            let native = if name == "condition-predicate" {
                Native::ConditionPredicate(args[0].clone())
            } else {
                if !crate::primitives::is_procedure(vm, &args[1]) {
                    let condition = vm.failure_condition(
                        "&assertion",
                        "Expected procedure",
                        Some(Value::symbol("condition-accessor")?),
                        core::slice::from_ref(&args[1]),
                    )?;
                    return Ok(Action::Raise(condition, false));
                }
                Native::ConditionAccessor(args[0].clone(), args[1].clone())
            };
            vm.heap.alloc(Object::Native(native))?
        }
        "%condition-component" => {
            count(args, 2)?;
            component(vm, &args[0], &args[1])?
        }
        "%rcd-rtd" | "%rcd-parent" | "%rcd-protocol" => {
            count(args, 1)?;
            let Ok(Object::ConstructorDescriptor {
                rtd,
                parent,
                protocol,
            }) = vm.heap.get(&args[0])
            else {
                return Err(assertion("Expected constructor descriptor"));
            };
            match name {
                "%rcd-rtd" => rtd.clone(),
                "%rcd-parent" => parent.clone().unwrap_or(Value::Boolean(false)),
                _ => protocol.clone().unwrap_or(Value::Boolean(false)),
            }
        }
        "%make-record" => {
            count(args, 2)?;
            let work = RecordWork::Instance {
                rtd: args[0].clone(),
                spine: ListSpine::new(args[1].clone()),
                fields: Vec::new(),
                restarting: false,
            };
            return vm.start_native_work(PendingWork::Record(work), true);
        }
        _ => {
            count(
                args,
                if name == "record-field-mutable?" {
                    2
                } else {
                    1
                },
            )?;
            let t = descriptor(vm, &args[0])?;
            match name {
                "record-type-name" => Value::Symbol(t.name.clone()),
                "record-type-parent" => t.parent.clone().unwrap_or(Value::Boolean(false)),
                "record-type-uid" => t
                    .uid
                    .as_ref()
                    .map(|name| Value::Symbol(name.clone()))
                    .unwrap_or(Value::Boolean(false)),
                "record-type-generative?" => Value::Boolean(t.uid.is_none()),
                "record-type-sealed?" => Value::Boolean(t.sealed),
                "record-type-opaque?" => Value::Boolean(t.opaque),
                "record-field-mutable?" => {
                    let index = crate::primitives::collection_index(vm, &args[1])?;
                    Value::Boolean(
                        t.fields
                            .get(index)
                            .ok_or_else(|| assertion("Field index out of bounds"))?
                            .1,
                    )
                }
                "record-type-field-names" => {
                    let mut fields = Vec::new();
                    fields.try_reserve_exact(t.fields.len()).map_err(|_| {
                        Error::allocation_failed("Record field names allocation failed")
                    })?;
                    let work = RecordWork::Names {
                        rtd: args[0].clone(),
                        fields,
                    };
                    return vm.start_native_work(PendingWork::Record(work), true);
                }
                "%rtd-total" => vm.num(crate::Number::integer(t.total() as i64))?,
                "%rtd-own" => vm.num(crate::Number::integer(t.fields.len() as i64))?,
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::Unsupported,
                        "Unknown record procedure",
                    ));
                }
            }
        }
    };
    Action::return_values([value])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    fn child(vm: &mut Vm, parent: Option<Value>) -> Result<Value> {
        make_type(
            vm,
            RecordType {
                name: SymbolName::from("child"),
                parent,
                uid: None,
                sealed: false,
                opaque: false,
                declared_opaque: false,
                depth: 1,
                fields: Vec::new(),
                field_name_bytes: 0,
                offset: 0,
            },
        )
    }

    #[test]
    fn implicit_constructor_builds_the_whole_parent_chain_at_the_limit() {
        let mut vm = Vm::default();
        let mut types = Vec::new();
        for _ in 0..MAX_RECORD_DEPTH {
            types.push(child(&mut vm, types.last().cloned()).unwrap());
        }
        let leaf = types.last().unwrap().clone();
        assert_eq!(
            child(&mut vm, Some(leaf.clone())).unwrap_err().kind,
            ErrorKind::Restriction
        );
        let mut current = Some(make_rcd(&mut vm, leaf, None, None).unwrap());
        for expected in types.iter().rev() {
            let Object::ConstructorDescriptor {
                rtd,
                parent,
                protocol,
            } = vm.heap.get(current.as_ref().unwrap()).unwrap()
            else {
                panic!()
            };
            assert_eq!(rtd, expected);
            assert!(protocol.is_none());
            current = parent.clone();
        }
        assert!(current.is_none());
    }

    #[test]
    fn implicit_constructor_checks_cancellation_and_reuses_explicit_parent() {
        let mut vm = Vm::default();
        let root = child(&mut vm, None).unwrap();
        let leaf = child(&mut vm, Some(root.clone())).unwrap();
        let explicit = make_rcd(&mut vm, root.clone(), None, None).unwrap();
        let result = make_rcd(&mut vm, leaf.clone(), Some(explicit.clone()), None).unwrap();
        let Object::ConstructorDescriptor { parent, .. } = vm.heap.get(&result).unwrap() else {
            panic!()
        };
        assert_eq!(parent.as_ref(), Some(&explicit));
        assert_eq!(
            make_rcd(&mut vm, root, Some(explicit), None)
                .unwrap_err()
                .kind,
            ErrorKind::Assertion
        );
        vm.cancel();
        assert_eq!(
            make_rcd(&mut vm, leaf, None, None).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }

    #[test]
    fn record_comparison_caps_bytes_and_preserves_declaration_precedence() {
        let long = "界".repeat(4097);
        let make = || RecordType {
            name: SymbolName::from("test"),
            uid: None,
            parent: None,
            sealed: false,
            opaque: false,
            declared_opaque: false,
            depth: 1,
            offset: 0,
            fields: alloc::vec![(SymbolName::from(long.as_str()), false); 130],
            field_name_bytes: long.len() * 130,
        };
        let old = make();
        let mut new = make();
        assert!(!SymbolName::ptr_eq(&old.fields[0].0, &new.fields[0].0));
        let mut compare = FieldComparison::default();
        let mut calls = 0;
        loop {
            let start = compare.index * long.len() + compare.offset;
            let done = compare.advance(&old, &new).unwrap();
            let end = compare.index * long.len() + compare.offset;
            assert!((1..=4096).contains(&(end - start)));
            calls += 1;
            if done {
                break;
            }
        }
        assert_eq!(calls, (130 * long.len()).div_ceil(4096));
        new.fields[0].0 = SymbolName::from("other");
        new.fields[129].1 = true;
        let mut compare = FieldComparison::default();
        for step in [64, 128] {
            assert!(!compare.advance(&old, &new).unwrap());
            assert_eq!(compare.index, step);
        }
        assert_eq!(
            compare.advance(&old, &new).unwrap_err().message,
            "Incompatible nongenerative record declaration"
        );
        new.fields[129].1 = false;
        let mut compare = FieldComparison::default();
        for _ in 0..2 {
            assert!(!compare.advance(&old, &new).unwrap());
        }
        assert_eq!(
            compare.advance(&old, &new).unwrap_err().message,
            "Incompatible nongenerative record fields"
        );
    }

    #[test]
    fn registry_preserves_uids_through_gc_and_accepts_reuse_at_capacity() {
        fn record(uid: SymbolName, sealed: bool) -> RecordType {
            RecordType {
                name: uid.clone(),
                uid: Some(uid),
                parent: None,
                sealed,
                opaque: false,
                declared_opaque: false,
                depth: 1,
                fields: Vec::new(),
                field_name_bytes: 0,
                offset: 0,
            }
        }
        let mut vm = Vm::default();
        let mut records = Vec::new();
        for step in 0..4096 {
            let uid: SymbolName = format!("uid-{:04}", (step * 37) % 4096).into();
            let descriptor = make_type(&mut vm, record(uid.clone(), false)).unwrap();
            records.push((uid, descriptor));
        }
        assert_eq!(vm.control.record_uids.len(), 4096);
        vm.try_collect_garbage().unwrap();
        for (uid, descriptor) in &records {
            assert_eq!(
                make_type(&mut vm, record(uid.clone(), false)).unwrap(),
                *descriptor
            );
        }
        assert_eq!(
            make_type(&mut vm, record("overflow".into(), false))
                .unwrap_err()
                .kind,
            ErrorKind::Restriction
        );
        assert_eq!(
            make_type(&mut vm, record(records[12].0.clone(), true))
                .unwrap_err()
                .kind,
            ErrorKind::Assertion
        );
        assert_eq!(vm.control.record_uids.len(), 4096);
    }
}
