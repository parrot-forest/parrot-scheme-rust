mod collection;
#[cfg(feature = "test-support")]
#[path = "heap/continuation_cursor_probe.rs"]
mod continuation_cursor_probe;
#[cfg(feature = "test-support")]
pub use continuation_cursor_probe::ContinuationCursorProbe;
mod pair_pages;
mod vector_slots;
use crate::env_bindings::EnvBindings;
use crate::gc_work::{TraceSink, Worklist};
use crate::vm::Continuation;
use crate::{Error, ErrorKind, Number, Result};
use alloc::{string::String, vec::Vec};
pub(crate) use collection::CollectionProgress;
pub(crate) use pair_pages::PAGE_TAG;
pub(crate) use vector_slots::{VectorIter, VectorSlots};

/// 标记位于不可变跨 VM 共享只读堆中的对象槽（与 `PAGE_TAG` 最高位互斥，不改变 `Value` 尺寸）。
pub(crate) const SHARED_TAG: usize = 1 << (usize::BITS - 2);
/// 标记位于不可变跨 VM 共享只读函数表中的函数索引。
pub(crate) const SHARED_FN_TAG: usize = 1 << (usize::BITS - 1);
/// 标记位于零拷贝直连 `CompiledProgram` 中的只读函数索引。
pub(crate) const COMPILED_FN_TAG: usize = 1 << (usize::BITS - 2);

pub(crate) fn is_shared_object(value: &Value) -> bool {
    matches!(value, Value::Object(id) if (*id & SHARED_TAG) != 0)
}

pub(crate) fn is_shared_function(id: usize) -> bool {
    (id & (SHARED_FN_TAG | COMPILED_FN_TAG)) != 0
}

pub(crate) struct SharedHeap {
    pub(crate) objects: alloc::boxed::Box<[Object]>,
}

/// Retain the encoding buffer of a long runtime symbol. Literal and short
/// names still share their bytes in one allocation.
#[derive(Clone, Debug)]
pub(crate) enum SymbolName {
    Shared(triomphe::Arc<str>),
    Encoded(triomphe::Arc<String>),
}

impl SymbolName {
    #[cfg(test)]
    pub(crate) fn strong_count(&self) -> usize {
        match self {
            Self::Shared(name) => triomphe::Arc::strong_count(name),
            Self::Encoded(name) => triomphe::Arc::strong_count(name),
        }
    }
    pub(crate) fn ptr_eq(left: &Self, right: &Self) -> bool {
        match (left, right) {
            (Self::Shared(a), Self::Shared(b)) => triomphe::Arc::ptr_eq(a, b),
            (Self::Encoded(a), Self::Encoded(b)) => triomphe::Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl core::ops::Deref for SymbolName {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Shared(s) => s,
            Self::Encoded(s) => s.as_str(),
        }
    }
}
impl AsRef<str> for SymbolName {
    fn as_ref(&self) -> &str {
        self
    }
}
impl PartialEq for SymbolName {
    fn eq(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other) || **self == **other
    }
}
impl From<triomphe::Arc<str>> for SymbolName {
    fn from(s: triomphe::Arc<str>) -> Self {
        Self::Shared(s)
    }
}
#[cfg(test)]
impl From<&str> for SymbolName {
    fn from(s: &str) -> Self {
        Self::Shared(triomphe::Arc::from(s))
    }
}
#[cfg(test)]
impl From<String> for SymbolName {
    fn from(s: String) -> Self {
        Self::Shared(triomphe::Arc::from(s))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Unspecified,
    Nil,
    Boolean(bool),
    Character(char),
    Symbol(SymbolName),
    Object(usize),
    Primitive(&'static str),
    Host(usize),
    NativeHost(usize),
}
impl Value {
    pub(crate) fn symbol(name: &str) -> Result<Self> {
        let name = triomphe::Arc::try_from_header_and_str((), name)
            .map_err(|_| Error::allocation_failed("Symbol spelling allocation failed"))?;
        Ok(Self::Symbol(SymbolName::Shared(name.into())))
    }

    pub(crate) fn encoded_symbol(name: String) -> Result<Self> {
        let value = triomphe::Arc::try_new(name)
            .map_err(|_| Error::allocation_failed("Symbol spelling allocation failed"))?;
        Ok(Self::Symbol(SymbolName::Encoded(value)))
    }

    pub fn truth(&self) -> bool {
        *self != Self::Boolean(false)
    }
}

#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(crate) enum Object {
    HostReference(crate::HostReference),
    Number(Number),
    String(Vec<char>, bool),
    Pair(Value, Value, bool),
    PagedPair,
    Vector(VectorSlots, bool),
    Bytevector(Vec<u8>, bool),
    Closure {
        function: usize,
        env: Value,
    },
    CaseClosure(Vec<Value>),
    Env {
        parent: Option<Value>,
        bindings: EnvBindings,
    },
    /// Contiguous lexical parameter frame for O(1) `(depth, slot)` access with
    /// zero per-call `String` cloning or AVL node allocation.
    LexicalEnv {
        parent: Value,
        slots: Vec<Option<Value>>,
        names: triomphe::Arc<Vec<String>>,
    },
    Continuation(triomphe::Arc<Continuation>),
    RecordType(crate::records::RecordType),
    Record(Value, Vec<Value>),
    ConstructorDescriptor {
        rtd: Value,
        parent: Option<Value>,
        protocol: Option<Value>,
    },
    Native(crate::records::Native),
    Condition(Vec<Value>),
    Hashtable(crate::hashtables::Table),
    EvaluationEnvironment(crate::libraries::SharedImports),
    Port(crate::ports::Port),
    ReaderToken(crate::port_token::Token),
    Eof,
    Codec(crate::codecs::Codec),
    Transcoder(crate::codecs::Transcoder),
    Syntax(triomphe::Arc<crate::syntax::Wrapped>),
    SyntaxPlan(triomphe::Arc<crate::syntax::Plan>),
    VariableTransformer(Value),
    PortPosition {
        owner: Value,
        cookie: Value,
        ahead: Vec<u32>,
        eof: bool,
    },
    Promise {
        thunk: Value,
        value: Option<Value>,
    },
    Enumeration {
        universe: Value,
        members: Vec<bool>,
    },
}
impl Object {
    pub(crate) fn is_pair(&self) -> bool {
        matches!(self, Self::Pair(..) | Self::PagedPair)
    }
    fn binding_logical_bytes(name: &str) -> usize {
        32 + name.len()
    }

    fn binding_bytes(name: &str) -> usize {
        Self::binding_logical_bytes(name) + core::mem::size_of::<(String, Option<Value>)>()
    }

    fn logical_bytes(&self) -> usize {
        32 + match self {
            Self::Number(n) => n.bytes(),
            Self::String(s, _) => 16 + s.len().saturating_mul(4),
            Self::Bytevector(v, _) => 16 + v.len(),
            Self::Vector(v, _) => 16 + v.len().saturating_mul(8),
            Self::CaseClosure(v) => 16 + v.len().saturating_mul(8),
            Self::Env { bindings, .. } => {
                48 + bindings
                    .iter()
                    .map(|(name, _)| Self::binding_logical_bytes(name))
                    .sum::<usize>()
            }
            Self::LexicalEnv { slots, .. } => 48 + slots.len().saturating_mul(8),
            Self::Record(_, values) | Self::Condition(values) => {
                16 + values.len().saturating_mul(8)
            }
            Self::Continuation(k) => k.logical_bytes(),
            Self::ReaderToken(t) => 64 + t.chars.len().saturating_mul(4),
            Self::Port(p) => 128 + p.buffered_bytes(),
            Self::Pair(..)
            | Self::Closure { .. }
            | Self::ConstructorDescriptor { .. }
            | Self::Native(_)
            | Self::Promise { .. }
            | Self::Eof
            | Self::HostReference(_)
            | Self::Codec(_)
            | Self::VariableTransformer(_) => 0,
            _ => self.bytes().saturating_sub(core::mem::size_of::<Self>()),
        }
    }
    fn bytes(&self) -> usize {
        core::mem::size_of::<Self>()
            + match self {
                Self::Number(n) => n.bytes(),
                Self::String(s, _) => s.capacity() * 4,
                Self::Pair(_, _, _) | Self::PagedPair | Self::Closure { .. } => 0,
                Self::Vector(v, _) => v.capacity() * core::mem::size_of::<Value>() + v.edit_bytes(),
                Self::CaseClosure(v) => v.capacity() * core::mem::size_of::<Value>(),
                Self::Bytevector(v, _) => v.capacity(),
                Self::Env { bindings, .. } => {
                    bindings.iter().map(|(k, _)| Self::binding_bytes(k)).sum()
                }
                Self::LexicalEnv { slots, .. } => {
                    slots.len().saturating_mul(core::mem::size_of::<Option<Value>>())
                }
                Self::Continuation(continuation) => {
                    continuation.bytes()
                        + core::mem::size_of::<Continuation>()
                        + core::mem::size_of::<usize>()
                }
                Self::RecordType(t) => t.bytes(),
                Self::Record(_, fields) => fields.len() * core::mem::size_of::<Value>(),
                Self::ConstructorDescriptor { .. } | Self::Native(_) | Self::Promise { .. } => 0,
                Self::Condition(parts) => parts.len() * core::mem::size_of::<Value>(),
                Self::Hashtable(t) => t.bytes(),
                Self::EvaluationEnvironment(imports) => imports
                    .iter()
                    .map(|(n, b)| n.len() + b.canonical.len() + core::mem::size_of_val(b) + 64)
                    .sum(),
                Self::Enumeration { members, .. } => members.capacity(),
                Self::Port(p) => p.bytes(),
                Self::ReaderToken(t) => t.chars.capacity().saturating_mul(4),
                Self::Eof | Self::HostReference(_) => 0,
                Self::Codec(_) | Self::Transcoder(_) => 0,
                Self::Syntax(syntax) => syntax.bytes(),
                Self::SyntaxPlan(plan) => plan.bytes(),
                Self::VariableTransformer(_) => 0,
                Self::PortPosition { ahead, .. } => ahead.capacity() * 4,
            }
    }
    // Variable-width indexed fields are visited separately by the mark cursor.
    fn direct_children(
        &self,
        out: &mut impl TraceSink<Value>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        match self {
            Self::Pair(car, cdr, _) => {
                // LIFO 标记先处理 car，沿 cdr 前进时不会积累整条列表的元素。
                for child in [cdr, car] {
                    if let Value::Object(_) = child {
                        out.push(child.clone());
                    }
                }
            }
            Self::Closure { env, .. } => out.push(env.clone()),
            Self::Env { parent, .. } => {
                out.extend(parent.iter().cloned());
            }
            Self::LexicalEnv { parent, .. } => {
                out.push(parent.clone());
            }
            Self::Continuation(continuation) => {
                continuation.roots(out, &mut crate::gc_work::RootScan::new(cancellation))?
            }
            Self::Hashtable(t) => t.trace_procedures(out),
            Self::Port(p) => p.roots(out),
            Self::ReaderToken(t) => out.push(t.owner.clone()),
            Self::Transcoder(t) => out.push(t.codec.clone()),
            Self::Syntax(syntax) => syntax
                .datum
                .trace_roots(out, &mut crate::gc_work::RootScan::new(cancellation))?,
            Self::SyntaxPlan(plan) => {
                plan.roots(out, &mut crate::gc_work::RootScan::new(cancellation))?
            }
            Self::VariableTransformer(procedure) => out.push(procedure.clone()),
            Self::PortPosition { owner, cookie, .. } => {
                out.push(owner.clone());
                out.push(cookie.clone());
            }
            Self::Record(rtd, _) => out.push(rtd.clone()),
            Self::RecordType(t) => out.extend(t.parent.iter().cloned()),
            Self::Promise { thunk, value } => {
                out.push(thunk.clone());
                out.extend(value.iter().cloned());
            }
            Self::Enumeration { universe, .. } => out.push(universe.clone()),
            Self::ConstructorDescriptor {
                rtd,
                parent,
                protocol,
            } => {
                out.push(rtd.clone());
                out.extend(parent.iter().cloned());
                out.extend(protocol.iter().cloned());
            }
            Self::Native(native) => native.roots(out),
            _ => {}
        }
        Ok(())
    }
}
struct Slot {
    object: Option<Object>,
    source: Option<alloc::boxed::Box<crate::SourceSpan>>,
    bytes: usize,
    logical_bytes: usize,
    mark_epoch: u32,
}
pub(crate) struct Heap {
    filling: Option<usize>,
    scalar_fill: Option<(usize, usize)>,
    pub budget: Option<crate::resources::ResourceBudget>,
    pub(crate) shared: Option<triomphe::Arc<SharedHeap>>,
    slots: Vec<Slot>,
    pages: pair_pages::Pages,
    free: Vec<usize>,
    pub live: usize,
    pub bytes: usize,
    pub collections: usize,
    mark_epoch: u32,
    collection: Option<alloc::boxed::Box<collection::Collection>>,
    collection_dirty: bool,
    retiring: Option<alloc::boxed::Box<Option<collection::Retired>>>,
    max_objects: usize,
    max_bytes: usize,
}
impl Heap {
    pub fn new(max_objects: usize, max_bytes: usize) -> Self {
        Self {
            budget: None,
            shared: None,
            filling: None,
            scalar_fill: None,
            slots: Vec::new(),
            pages: pair_pages::Pages::default(),
            free: Vec::new(),
            live: 0,
            bytes: 0,
            collections: 0,
            mark_epoch: 0,
            collection: None,
            collection_dirty: false,
            retiring: None,
            max_objects,
            max_bytes,
        }
    }
    pub(crate) fn retirement_workspace_limit(&self, current: usize) -> usize {
        current.saturating_add(self.max_bytes.saturating_sub(self.bytes))
    }
    pub(crate) fn update_retirement_workspace(&mut self, before: usize, after: usize) {
        self.bytes = self.bytes - before + after;
    }
    fn check_new_object(&self, bytes: usize, logical_bytes: usize) -> Result<()> {
        if self.live >= self.max_objects || bytes > self.max_bytes.saturating_sub(self.bytes) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed heap limit exceeded",
            ));
        }
        if let Some(budget) = &self.budget {
            budget.check_allocation(logical_bytes as u64)?;
        }
        Ok(())
    }

    pub(crate) fn check_environment<'a>(
        &self,
        names: impl Iterator<Item = &'a String>,
        mut charge_work: impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        let empty = Object::Env {
            parent: None,
            bindings: EnvBindings::default(),
        };
        let mut bytes = empty.bytes();
        let mut logical = empty.logical_bytes();
        let mut pending_work = 0usize;
        charge_work(0)?;
        for (index, name) in names.enumerate() {
            bytes = bytes.saturating_add(Object::binding_bytes(name));
            logical = logical.saturating_add(Object::binding_logical_bytes(name));
            pending_work = pending_work.saturating_add(4).saturating_add(name.len());
            if index % 64 == 63 {
                self.check_new_object(bytes, logical)?;
                charge_work((pending_work / 64) as u64)?;
                pending_work %= 64;
            }
        }
        self.check_new_object(bytes, logical)?;
        charge_work((pending_work / 64) as u64)
    }

    pub fn alloc(&mut self, mut object: Object) -> Result<Value> {
        self.alloc_retained(&mut object)
    }

    /// Reject without consuming the caller's object; transfer only after all
    /// fallible checks, reservations and ledger updates have succeeded.
    pub(crate) fn alloc_retained(&mut self, object: &mut Object) -> Result<Value> {
        self.collection_dirty = true;
        let bytes = object.bytes();
        let logical_bytes = object.logical_bytes();
        self.check_new_object(bytes, logical_bytes)?;
        // Reserve before charging or publishing a slot so failed host growth
        // leaves the object table and its cumulative ledger unchanged.
        if self.free.is_empty() {
            self.slots
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Managed heap slot allocation failed"))?;
            // Every slot can become free in one sweep. Reserve its bookkeeping
            // here, where allocation failure can still reject the new object.
            self.free.try_reserve(self.slots.len() + 1).map_err(|_| {
                Error::allocation_failed("Managed heap slot bookkeeping allocation failed")
            })?;
        }
        if let Some(budget) = &self.budget {
            budget.allocate(logical_bytes as u64)?;
        }
        let slot = Slot {
            object: Some(core::mem::replace(object, Object::Eof)),
            source: None,
            bytes,
            logical_bytes,
            mark_epoch: 0,
        };
        let id = if let Some(id) = self.free.pop() {
            self.slots[id] = slot;
            id
        } else {
            self.slots.push(slot);
            self.slots.len() - 1
        };
        self.live += 1;
        self.bytes += bytes;
        Ok(Value::Object(id))
    }

    /// Exact-capacity initial allocation used by `Vm::from_template` so an idle
    /// shared VM reserves 1 slot (~280 B) instead of `Vec::push`'s default 4 (~1.1 KiB).
    pub(crate) fn alloc_single_initial(&mut self, object: Object) -> Result<Value> {
        debug_assert!(self.slots.is_empty() && self.free.is_empty());
        let bytes = object.bytes();
        let logical_bytes = object.logical_bytes();
        self.check_new_object(bytes, logical_bytes)?;
        self.slots
            .try_reserve_exact(1)
            .map_err(|_| Error::allocation_failed("Managed heap slot allocation failed"))?;
        self.free
            .try_reserve_exact(1)
            .map_err(|_| Error::allocation_failed("Managed heap slot bookkeeping allocation failed"))?;
        if let Some(budget) = &self.budget {
            budget.allocate(logical_bytes as u64)?;
        }
        self.slots.push(Slot {
            object: Some(object),
            source: None,
            bytes,
            logical_bytes,
            mark_epoch: 0,
        });
        self.live = 1;
        self.bytes = bytes;
        Ok(Value::Object(0))
    }

    pub(crate) fn alloc_vector(&mut self, values: &mut Vec<Value>, mutable: bool) -> Result<Value> {
        let mut object = Object::Vector(core::mem::take(values).into(), mutable);
        let result = self.alloc_retained(&mut object);
        if result.is_err() {
            let Object::Vector(retained, _) = object else {
                unreachable!("rejected vector must remain owned by its caller");
            };
            *values = retained.into_buffer();
        }
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn prepare_vector_allocation_probe(&mut self) -> Result<()> {
        while !self.free.is_empty() || self.slots.len() < self.slots.capacity() {
            self.alloc(Object::Eof)?;
        }
        // Force both slot and free-list reservations in the next publication.
        // Only called before enabling the test allocator's rejection window.
        self.free.shrink_to_fit();
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn set_test_object_limit(&mut self, limit: usize) -> usize {
        core::mem::replace(&mut self.max_objects, limit)
    }

    pub(crate) fn extract_slot(&mut self, id: usize) -> Option<Object> {
        self.slots.get_mut(id)?.object.take()
    }

    pub fn get(&self, value: &Value) -> Result<&Object> {
        self.get_optional(value)
            .ok_or_else(|| Error::try_message(ErrorKind::Type, "Unexpected value type"))
    }
    pub(crate) fn get_optional(&self, value: &Value) -> Option<&Object> {
        if let Value::Object(id) = value {
            if id & PAGE_TAG != 0 {
                return self.pages.exists(*id).then_some(&Object::PagedPair);
            }
            if id & SHARED_TAG != 0 {
                return self
                    .shared
                    .as_deref()
                    .and_then(|s| s.objects.get(id & !SHARED_TAG));
            }
            return self.slots.get(*id).and_then(|s| s.object.as_ref());
        }
        None
    }
    pub(crate) fn source(&self, value: &Value) -> Option<&crate::SourceSpan> {
        let Value::Object(id) = value else {
            return None;
        };
        if id & PAGE_TAG != 0 {
            return self.pages.source(*id);
        }
        if id & SHARED_TAG != 0 {
            return None;
        }
        self.slots.get(*id)?.source.as_deref()
    }
    fn object_for_update(&mut self, target: &Value) -> Option<&mut Object> {
        self.collection_dirty = true;
        let Value::Object(id) = target else {
            return None;
        };
        if id & (PAGE_TAG | SHARED_TAG) != 0 {
            return None;
        }
        self.slots.get_mut(*id)?.object.as_mut()
    }
    pub(crate) fn set_string_character(
        &mut self,
        target: &Value,
        index: usize,
        c: char,
    ) -> Result<()> {
        *self
            .writable_chars(target)?
            .get_mut(index)
            .ok_or_else(|| Error::try_message(ErrorKind::Range, "String index out of range"))? = c;
        Ok(())
    }
    pub(crate) fn writable_chars(&mut self, target: &Value) -> Result<&mut [char]> {
        match self.object_for_update(target) {
            Some(Object::String(chars, true)) => Ok(chars),
            Some(Object::String(_, false)) => Err(Error::try_message(
                ErrorKind::Assertion,
                "Mutation of immutable literal",
            )),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected string")),
        }
    }
    pub(crate) fn set_bytevector_octet(
        &mut self,
        target: &Value,
        index: usize,
        byte: u8,
    ) -> Result<()> {
        match self.object_for_update(target) {
            Some(Object::Bytevector(bytes, true)) => {
                *bytes.get_mut(index).ok_or_else(|| {
                    Error::try_message(ErrorKind::Range, "Bytevector index out of range")
                })? = byte;
                Ok(())
            }
            Some(Object::Bytevector(_, false)) => Err(Error::try_message(
                ErrorKind::Assertion,
                "Mutation of immutable literal",
            )),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected bytevector")),
        }
    }
    pub(crate) fn writable_bytes(&mut self, target: &Value) -> Result<&mut [u8]> {
        match self.object_for_update(target) {
            Some(Object::Bytevector(bytes, true)) => Ok(bytes),
            Some(Object::Bytevector(_, false)) => Err(Error::try_message(
                ErrorKind::Assertion,
                "Cannot mutate literal bytevector",
            )),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected bytevector")),
        }
    }

    // The caller has checked both ranges and charged the whole operation.
    pub(crate) fn copy_bytes(
        &mut self,
        source: &Value,
        from: usize,
        target: &Value,
        to: usize,
        count: usize,
    ) -> Result<()> {
        if source == target {
            self.writable_bytes(target)?
                .copy_within(from..from + count, to);
            return Ok(());
        }
        let (Value::Object(s), Value::Object(t)) = (source, target) else {
            return Err(Error::try_message(ErrorKind::Type, "Expected bytevector"));
        };
        let (low, high) = self.slots.split_at_mut((*s).max(*t));
        let (src, dst) = if s < t {
            (&low[*s], &mut high[0])
        } else {
            (&high[0], &mut low[*t])
        };
        let Some(Object::Bytevector(bytes, _)) = &src.object else {
            return Err(Error::try_message(ErrorKind::Type, "Expected bytevector"));
        };
        match dst.object.as_mut() {
            Some(Object::Bytevector(dest, true)) => {
                dest[to..to + count].copy_from_slice(&bytes[from..from + count]);
                Ok(())
            }
            Some(Object::Bytevector(_, false)) => Err(Error::try_message(
                ErrorKind::Assertion,
                "Cannot mutate literal bytevector",
            )),
            _ => Err(Error::try_message(ErrorKind::Type, "Expected bytevector")),
        }
    }
    pub(crate) fn set_record_field(
        &mut self,
        target: &Value,
        index: usize,
        replacement: Value,
    ) -> Result<()> {
        let Some(Object::Record(_, fields)) = self.object_for_update(target) else {
            return Err(Error::try_message(ErrorKind::Assertion, "Expected record"));
        };
        *fields
            .get_mut(index)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid record field index"))? =
            replacement;
        Ok(())
    }
    pub(crate) fn set_vector_element(
        &mut self,
        target: &Value,
        index: usize,
        value: Value,
    ) -> Result<()> {
        let available = self.max_bytes.saturating_sub(self.bytes);
        let Value::Object(id) = target else {
            return Err(Error::try_message(ErrorKind::Type, "Expected vector"));
        };
        let budget = self
            .budget
            .as_ref()
            .filter(|_| self.filling == Some(*id))
            .cloned();
        let added = self
            .mutable_slots(target)?
            .set(index, value, available, budget.as_ref())?;
        self.slots[*id].bytes += added;
        self.bytes += added;
        Ok(())
    }
    pub(crate) fn commit_vector_fill(&mut self, target: &Value, fill: Value) -> Result<()> {
        let Value::Object(id) = target else {
            return Err(Error::try_message(ErrorKind::Type, "Expected vector"));
        };
        let active = self.mutable_slots(target)?.begin(fill);
        self.filling = active.then_some(*id);
        Ok(())
    }
    // A scalar fill is visible as soon as its first page is written. No
    // Scheme instruction may inspect the raw buffer before the drain finishes.
    pub(crate) fn has_uniform_tail(&self, id: usize) -> bool {
        self.scalar_fill.is_some_and(|(owner, _)| id == owner)
    }
    pub(crate) fn commit_scalar_fill(&mut self, target: &Value) -> Result<()> {
        let Value::Object(id) = target else {
            return Err(Error::try_message(
                ErrorKind::Type,
                "Expected mutable buffer",
            ));
        };
        self.scalar_fill = Some((*id, 0));
        self.advance_scalar_fill();
        Ok(())
    }
    pub(crate) fn advance_scalar_fill(&mut self) -> bool {
        let Some((id, start)) = self.scalar_fill else {
            return false;
        };
        fn advance<T: Copy>(data: &mut [T], start: usize) -> Option<usize> {
            if data.is_empty() {
                return None;
            }
            let end = start.saturating_add(vector_slots::PAGE).min(data.len());
            let uniform = data[0];
            data[start..end].fill(uniform);
            (end < data.len()).then_some(end)
        }
        self.scalar_fill = match self.slots[id].object.as_mut() {
            Some(Object::String(data, true)) => advance(data, start),
            Some(Object::Bytevector(data, true)) => advance(data, start),
            _ => None,
        }
        .map(|next| (id, next));
        true
    }
    pub(crate) fn advance_vector_fill(&mut self) -> bool {
        let Some(id) = self.filling else {
            return false;
        };
        // The logical value is unchanged, so an overlapping mark remains valid.
        let slot = &mut self.slots[id];
        let more = match slot.object.as_mut() {
            Some(Object::Vector(values, _)) => {
                let before = values.edit_bytes();
                let more = values.advance();
                let released = before - values.edit_bytes();
                self.bytes -= released;
                slot.bytes -= released;
                more
            }
            _ => false,
        };
        if !more {
            self.filling = None;
        }
        true
    }
    #[cfg(test)]
    pub(crate) fn writable_vector(&mut self, target: &Value) -> Result<&mut [Value]> {
        Ok(self.mutable_slots(target)?.writable())
    }
    fn mutable_slots(&mut self, target: &Value) -> Result<&mut VectorSlots> {
        let Some(Object::Vector(values, mutable)) = self.object_for_update(target) else {
            return Err(Error::try_message(ErrorKind::Type, "Expected vector"));
        };
        if !*mutable {
            return Err(Error::try_message(ErrorKind::Assertion, "Immutable vector"));
        }
        Ok(values)
    }
    pub(crate) fn set_source(
        &mut self,
        value: &Value,
        source: Option<&crate::SourceSpan>,
    ) -> Result<()> {
        let (Value::Object(id), Some(source)) = (value, source) else {
            return Ok(());
        };
        if id & PAGE_TAG != 0 {
            return self.set_page_source(*id, source);
        }
        let slot = self
            .slots
            .get_mut(*id)
            .filter(|slot| slot.object.is_some())
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid source metadata owner"))?;
        if let Some(existing) = slot.source.as_deref_mut() {
            *existing = source.clone();
            return Ok(());
        }
        let bytes = core::mem::size_of::<crate::SourceSpan>() + 32;
        if bytes > self.max_bytes.saturating_sub(self.bytes) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed source metadata limit exceeded",
            ));
        }
        if let Some(budget) = &self.budget {
            budget.check_allocation(bytes as u64)?;
        }
        let owned =
            <alloc::boxed::Box<_> as fallible_collections::FallibleBox<_>>::try_new(source.clone())
                .map_err(|_| Error::allocation_failed("Source metadata allocation failed"))?;
        if let Some(budget) = &self.budget {
            budget.allocate(bytes as u64)?;
        }
        self.bytes += bytes;
        slot.bytes += bytes;
        slot.source = Some(owned);
        Ok(())
    }
    pub fn set_binding(&mut self, env: &Value, name: &str, value: Option<Value>) -> Result<()> {
        self.collection_dirty = true;
        let Value::Object(id) = env else {
            return Err(Error::try_message(ErrorKind::State, "Expected environment"));
        };
        if *id & SHARED_TAG != 0 {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Cannot mutate shared read-only environment",
            ));
        }
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid heap reference"))?;
        match &mut slot.object {
            Some(Object::LexicalEnv { slots, names, .. }) => {
                if let Some(idx) = names.iter().position(|n| n == name) {
                    slots[idx] = value;
                    return Ok(());
                }
                Err(Error::try_message(ErrorKind::State, "Unknown lexical binding"))
            }
            Some(Object::Env { bindings, .. }) => {
                if let Some(binding) = bindings.get_mut(name) {
                    *binding = value;
                    return Ok(());
                }
                let growth = Object::binding_bytes(name);
                let logical = Object::binding_logical_bytes(name);
                if growth > self.max_bytes.saturating_sub(self.bytes) {
                    return Err(Error::try_message(
                        ErrorKind::Resource,
                        "Managed heap byte limit exceeded",
                    ));
                }
                if let Some(budget) = &self.budget {
                    budget.check_allocation(logical as u64)?;
                }
                let entry = EnvBindings::prepare(name, value)?;
                if let Some(budget) = &self.budget {
                    budget.allocate(logical as u64)?;
                }
                bindings.publish(entry);
                slot.logical_bytes += logical;
                slot.bytes += growth;
                self.bytes += growth;
                Ok(())
            }
            _ => Err(Error::try_message(ErrorKind::State, "Expected environment")),
        }
    }

    #[inline]
    pub(crate) fn get_lexical_slot(&self, env: &Value, depth: u16, slot_idx: u16) -> Result<Value> {
        let mut cur = env;
        for _ in 0..depth {
            cur = match self.get(cur)? {
                Object::LexicalEnv { parent, .. } => parent,
                Object::Env {
                    parent: Some(parent),
                    ..
                } => parent,
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Expected enclosing lexical environment",
                    ));
                }
            };
        }
        let Object::LexicalEnv { slots, .. } = self.get(cur)? else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Expected lexical slot environment",
            ));
        };
        let Some(entry) = slots.get(slot_idx as usize) else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Lexical slot index out of bounds",
            ));
        };
        entry.clone().ok_or_else(|| {
            Error::try_message(ErrorKind::Uninitialized, "Uninitialized lexical binding")
        })
    }

    #[inline]
    pub(crate) fn set_lexical_slot(
        &mut self,
        env: &Value,
        depth: u16,
        slot_idx: u16,
        value: Value,
    ) -> Result<()> {
        self.collection_dirty = true;
        let mut cur = env.clone();
        for _ in 0..depth {
            cur = match self.get(&cur)? {
                Object::LexicalEnv { parent, .. } => parent.clone(),
                Object::Env {
                    parent: Some(parent),
                    ..
                } => parent.clone(),
                _ => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Expected enclosing lexical environment",
                    ));
                }
            };
        }
        let Value::Object(id) = cur else {
            return Err(Error::try_message(ErrorKind::State, "Expected environment"));
        };
        if (id & SHARED_TAG) != 0 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Cannot mutate shared read-only environment",
            ));
        }
        let slot = self
            .slots
            .get_mut(id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid heap reference"))?;
        let Some(Object::LexicalEnv { slots, .. }) = &mut slot.object else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Expected lexical slot environment",
            ));
        };
        let Some(entry) = slots.get_mut(slot_idx as usize) else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Lexical slot index out of bounds",
            ));
        };
        if entry.is_none() {
            return Err(Error::try_message(
                ErrorKind::Uninitialized,
                "Binding used before initialization",
            ));
        }
        *entry = Some(value);
        Ok(())
    }

    pub(crate) fn extract_port_output(&mut self, value: &Value) -> Result<Value> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let Object::Port(port) = self.get(value)? else {
            return Err(Error::try_message(ErrorKind::State, "Expected port"));
        };
        let next_revision = port.revision.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
        })?;
        let count = port.data.len();
        let mut output = if port.textual {
            Object::String(Vec::new(), true)
        } else {
            Object::Bytevector(Vec::new(), true)
        };
        let bytes = count.saturating_mul(if port.textual {
            core::mem::size_of::<char>()
        } else {
            1
        });
        self.check_new_object(
            output.bytes().saturating_add(bytes),
            output.logical_bytes().saturating_add(bytes),
        )?;
        let alloc_error = |_| Error::allocation_failed("Port result allocation failed");
        match &mut output {
            Object::String(chars, _) => {
                chars.try_reserve_exact(count).map_err(alloc_error)?;
                Extend::extend(
                    chars,
                    port.data
                        .iter()
                        .map(|&cp| char::from_u32(cp).expect("port scalar")),
                );
            }
            Object::Bytevector(bytes, _) => {
                bytes.try_reserve_exact(count).map_err(alloc_error)?;
                Extend::extend(bytes, port.data.iter().map(|&byte| byte as u8));
            }
            _ => unreachable!(),
        }
        // Allocate the result before clearing the source so failure is retryable.
        let result = self.alloc(output)?;
        let slot = &mut self.slots[*id];
        let Some(Object::Port(port)) = slot.object.as_mut() else {
            unreachable!()
        };
        port.data.clear();
        port.position = 0;
        port.revision = next_revision;
        slot.logical_bytes -= count * core::mem::size_of::<u32>();
        Ok(result)
    }

    /// 只更新读取位置。缓冲容量、已分配字节和 GC 引用保持不变。
    pub(crate) fn set_port_cursor(
        &mut self,
        value: &Value,
        position: usize,
        exhausted: bool,
    ) -> Result<()> {
        let Some(Object::Port(port)) = self.object_for_update(value) else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        port.revision = port.revision.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
        })?;
        port.position = position;
        port.exhausted = exhausted;
        Ok(())
    }

    pub(crate) fn start_port_encoder(&mut self, value: &Value) -> Result<()> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let Some(Object::Port(port)) = self
            .slots
            .get_mut(*id)
            .and_then(|slot| slot.object.as_mut())
        else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        port.revision = port.revision.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
        })?;
        port.encoder_first = false;
        Ok(())
    }

    /// Check live heap capacity and the cumulative budget before growing port storage.
    pub(crate) fn write_port_units(
        &mut self,
        value: &Value,
        data: &[u32],
        max_units: usize,
    ) -> Result<()> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid port reference"))?;
        let Some(Object::Port(p)) = slot.object.as_mut() else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let revision = p.revision.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
        })?;
        let requested_end = p
            .position
            .checked_add(data.len())
            .ok_or_else(|| Error::try_message(ErrorKind::Assertion, "Port position overflow"))?;
        if requested_end > max_units {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Port buffer limit exceeded",
            ));
        }
        let end = requested_end.min(crate::ports::LIMIT);
        let accepted = end.checked_sub(p.position).ok_or_else(|| {
            Error::try_message(ErrorKind::Restriction, "Port output exceeds limit")
        })?;
        let capacity = p.data.capacity();
        if end > p.data.len() {
            let target = if end > capacity {
                capacity.saturating_mul(2).min(crate::ports::LIMIT).max(end)
            } else {
                capacity
            };
            let requested_bytes = (target - capacity) * core::mem::size_of::<u32>();
            if requested_bytes > self.max_bytes.saturating_sub(self.bytes) {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Managed heap byte limit exceeded",
                ));
            }
            let growth = (end - p.data.len()) * core::mem::size_of::<u32>();
            if let Some(budget) = &self.budget {
                budget.allocate(growth as u64)?;
            }
            if target > capacity {
                p.data
                    .try_reserve_exact(target - p.data.len())
                    .map_err(|_| Error::allocation_failed("Port buffer allocation failed"))?;
                let added_bytes = (p.data.capacity() - capacity) * core::mem::size_of::<u32>();
                self.bytes += added_bytes;
                slot.bytes += added_bytes;
            }
            p.data.resize(end, 0);
            slot.logical_bytes += growth;
        }
        p.data[p.position..end].copy_from_slice(&data[..accepted]);
        p.position = end;
        p.revision = revision;
        if requested_end > end {
            Err(Error::try_message(
                ErrorKind::Restriction,
                "Port output exceeds limit",
            ))
        } else {
            Ok(())
        }
    }
    /// Reserve buffer space for one decoded unit before the caller consumes the
    /// underlying octet. A rejected allocation leaves both ports untouched.
    pub(crate) fn reserve_port_decoded_unit(&mut self, value: &Value, revision: u64) -> Result<()> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let unit = core::mem::size_of::<u32>();
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid port reference"))?;
        let Some(Object::Port(p)) = slot.object.as_mut() else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        if p.revision != revision {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Transcoded port changed during callback or continuation reentry",
            ));
        }
        let capacity = p.data.capacity();
        if p.data.len() < capacity {
            return Ok(());
        }
        let target = capacity
            .saturating_mul(2)
            .min(crate::ports::LIMIT)
            .max(p.data.len().saturating_add(1));
        if target <= capacity {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Decoded port buffer limit exceeded",
            ));
        }
        let growth = (target - capacity) * unit;
        if growth > self.max_bytes.saturating_sub(self.bytes) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed heap byte limit exceeded",
            ));
        }
        p.data
            .try_reserve_exact(target - p.data.len())
            .map_err(|_| Error::allocation_failed("Decoded port buffer allocation failed"))?;
        let added = (p.data.capacity() - capacity) * unit;
        self.bytes += added;
        slot.bytes += added;
        Ok(())
    }

    /// Append one already reserved decoded unit and advance the duplex counter.
    pub(crate) fn push_port_decoded_unit(
        &mut self,
        value: &Value,
        revision: u64,
        unit: u32,
    ) -> Result<()> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid port reference"))?;
        let Some(Object::Port(p)) = slot.object.as_mut() else {
            return Err(Error::try_message(
                ErrorKind::State,
                "Invalid port reference",
            ));
        };
        if p.revision != revision {
            return Err(Error::try_message(
                ErrorKind::Assertion,
                "Transcoded port changed during callback or continuation reentry",
            ));
        }
        let next_fetched = match p.duplex.as_deref() {
            Some(d) => Some(d.fetched.checked_add(1).ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Port byte position exceeded")
            })?),
            None => None,
        };
        if p.data.len() == p.data.capacity() {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Decoded port buffer limit exceeded",
            ));
        }
        // 每次追加一个解码单元记一次逻辑缓冲额度，与原提交路径的账本增量一致。
        if let Some(budget) = &self.budget {
            budget.allocate(core::mem::size_of::<u32>() as u64)?;
        }
        let next_revision = revision.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
        })?;
        p.data.push(unit);
        slot.logical_bytes += core::mem::size_of::<u32>();
        p.revision = next_revision;
        if let (Some(d), Some(next)) = (p.duplex.as_deref_mut(), next_fetched) {
            d.fetched = next;
        }
        Ok(())
    }

    pub fn replace(&mut self, value: &Value, mut object: Object) -> Result<()> {
        self.collection_dirty = true;
        let Value::Object(id) = value else {
            return Err(Error::try_message(ErrorKind::Type, "Expected heap object"));
        };
        if id & PAGE_TAG != 0 {
            let Object::Pair(car, cdr, true) = object else {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Invalid replacement for a pair",
                ));
            };
            return self.pages.edit_fields(*id, car, cdr);
        }
        self.exchange_slot(value, &mut object)
    }

    /// On success the caller receives the displaced object, on error it keeps the input.
    pub(crate) fn exchange_slot(&mut self, value: &Value, object: &mut Object) -> Result<()> {
        self.collection_dirty = true;
        let Value::Object(id) = value else {
            return Err(Error::try_message(ErrorKind::Type, "Expected heap object"));
        };
        let mut size = object.bytes();
        let logical_bytes = object.logical_bytes();
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid heap reference"))?;
        if slot.object.is_none() {
            return Err(Error::try_message(
                ErrorKind::State,
                "Retired heap reference",
            ));
        }
        if slot.source.is_some() {
            size += core::mem::size_of::<crate::SourceSpan>() + 32;
        }
        let total = self.bytes - slot.bytes;
        if size > self.max_bytes.saturating_sub(total) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed heap byte limit exceeded",
            ));
        }
        if let Some(budget) = &self.budget {
            budget.allocate(logical_bytes.saturating_sub(slot.logical_bytes) as u64)?;
        }
        self.bytes = total + size;
        slot.bytes = size;
        slot.logical_bytes = logical_bytes;
        core::mem::swap(slot.object.as_mut().expect("checked occupied slot"), object);
        Ok(())
    }
    /// 一次提交解码器和底层端口，两个位置共用同一次内存额度预检。
    pub(crate) fn replace_input_ports(
        &mut self,
        raw: (&Value, crate::ports::Port),
        decoded: (&Value, crate::ports::Port),
    ) -> Result<()> {
        self.collection_dirty = true;
        if raw.0 == decoded.0 {
            return Err(Error::try_message(
                ErrorKind::State,
                "Identical backing and decoded ports",
            ));
        }
        let mut sizes = [(0usize, 0usize, 0usize); 2];
        let mut total = self.bytes;
        let mut growth = 0u64;
        let mut updates = [raw, decoded];
        for ((value, port), size) in updates.iter_mut().zip(&mut sizes) {
            let Value::Object(id) = value else {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Invalid port reference",
                ));
            };
            let slot = self
                .slots
                .get(*id)
                .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid port reference"))?;
            let Some(Object::Port(old)) = slot.object.as_ref() else {
                return Err(Error::try_message(ErrorKind::State, "Expected port"));
            };
            port.revision = old.revision.checked_add(1).ok_or_else(|| {
                Error::try_message(ErrorKind::Resource, "Port revision limit exceeded")
            })?;
            // 替换端口时其余固定开销及源位置均保留，只更新缓冲区所占字节。
            let bytes = slot.bytes - old.bytes() + port.bytes();
            let logical = slot.logical_bytes - old.buffered_bytes() + port.buffered_bytes();
            total -= slot.bytes;
            if bytes > self.max_bytes.saturating_sub(total) {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Managed heap byte limit exceeded",
                ));
            }
            total += bytes;
            growth = growth.saturating_add(logical.saturating_sub(slot.logical_bytes) as u64);
            *size = (*id, bytes, logical);
        }
        if let Some(budget) = &self.budget {
            budget.allocate(growth)?;
        }
        for ((_, port), (id, bytes, logical)) in updates.into_iter().zip(sizes) {
            let slot = &mut self.slots[id];
            slot.bytes = bytes;
            slot.logical_bytes = logical;
            slot.object = Some(Object::Port(port));
        }
        self.bytes = total;
        Ok(())
    }

    pub fn append_reader_token(
        &mut self,
        value: &Value,
        c: char,
        progress: crate::port_token::Progress,
    ) -> Result<()> {
        let Value::Object(id) = value else {
            return Err(Error::try_message(ErrorKind::Type, "Expected reader token"));
        };
        let slot = self
            .slots
            .get_mut(*id)
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid reader token"))?;
        let Some(Object::ReaderToken(token)) = slot.object.as_mut() else {
            return Err(Error::try_message(ErrorKind::Type, "Expected reader token"));
        };
        let capacity = token.chars.capacity();
        let target = if token.chars.len() == capacity {
            capacity.saturating_mul(2).max(16)
        } else {
            capacity
        };
        let growth = target.saturating_sub(capacity).saturating_mul(4);
        if growth > self.max_bytes.saturating_sub(self.bytes) {
            return Err(Error::try_message(
                ErrorKind::Resource,
                "Managed heap byte limit exceeded",
            ));
        }
        if let Some(budget) = &self.budget {
            budget.allocate(4)?;
        }
        if target > capacity {
            token
                .chars
                .try_reserve_exact(target - token.chars.len())
                .map_err(|_| Error::allocation_failed("Reader token allocation failed"))?;
        }
        token.chars.push(c);
        token.progress = progress;
        let actual_growth = token
            .chars
            .capacity()
            .saturating_sub(capacity)
            .saturating_mul(4);
        slot.bytes += actual_growth;
        slot.logical_bytes += 4;
        self.bytes += actual_growth;
        Ok(())
    }
    #[cfg(test)]
    pub fn collect(&mut self, roots: Vec<Value>) {
        self.collect_with_code(roots.into(), Worklist::new(), &[], None)
            .unwrap();
    }
    #[cfg(test)]
    pub(crate) fn collect_with_code(
        &mut self,
        roots: Worklist<Value>,
        code_roots: Worklist<usize>,
        functions: &[crate::compiler::Function],
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<Vec<bool>> {
        let result = (|| {
            self.begin_collection(roots, code_roots, functions.len(), cancellation)?;
            loop {
                match self.advance_collection(functions, 64, cancellation)? {
                    CollectionProgress::Complete => return self.finish_collection(),
                    CollectionProgress::Pending => {}
                    CollectionProgress::Invalidated => {
                        return Err(Error::try_message(
                            ErrorKind::State,
                            "Heap collection was invalidated",
                        ));
                    }
                }
            }
        })();
        if result.is_err() {
            // This test-only synchronous caller drains the same retirement
            // pages; detached slot payloads remain owned by the heap.
            self.discard_collection();
            while self.has_retired_collection() {
                self.retire_collection_slice(None)?;
            }
        }
        result
    }
}

#[cfg(test)]
#[path = "heap_syntax_gc_tests.rs"]
mod syntax_gc_tests;

#[cfg(test)]
#[path = "heap_sweep_tests.rs"]
mod sweep_tests;

#[cfg(feature = "test-support")]
pub use collection::{EnvironmentGcProbe, SyntaxCursorProbe};

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    #[test]
    fn indexed_environment_scan_traces_every_binding_and_parent_after_rotations() {
        let mut heap = Heap::new(9000, 16 << 20);
        let parent = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let mut bindings = EnvBindings::default();
        let mut children = Vec::new();
        for index in (0..4097).rev() {
            let child = heap
                .alloc(Object::Pair(Value::Nil, Value::Nil, false))
                .unwrap();
            bindings
                .insert(&alloc::format!("v{index:05}"), Some(child.clone()))
                .unwrap();
            children.push(child);
        }
        bindings.insert("empty", None).unwrap();
        let env = heap
            .alloc(Object::Env {
                parent: Some(parent.clone()),
                bindings,
            })
            .unwrap();
        let garbage = heap.alloc(Object::Eof).unwrap();
        heap.collect(vec![env]);
        assert_eq!(heap.live, 4099);
        assert!(heap.get(&parent).is_ok());
        assert!(children.iter().all(|value| heap.get(value).is_ok()));
        assert!(heap.get(&garbage).is_err());
        heap.collect(vec![]);
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }

    #[test]
    fn indexed_environment_scan_cancels_without_sweeping_and_retries() {
        let mut heap = Heap::new(8, 16 << 20);
        let child = heap.alloc(Object::Eof).unwrap();
        let mut bindings = EnvBindings::default();
        for index in 0..8192 {
            bindings
                .insert(&alloc::format!("v{index:05}"), Some(child.clone()))
                .unwrap();
        }
        let env = heap
            .alloc(Object::Env {
                parent: None,
                bindings,
            })
            .unwrap();
        let garbage = heap.alloc(Object::Eof).unwrap();
        let before = (heap.live, heap.bytes, heap.collections);
        let token = crate::Cancellation::after_polls(3).0;
        let error = heap
            .collect_with_code(vec![env.clone()].into(), Worklist::new(), &[], Some(&token))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!((heap.live, heap.bytes, heap.collections), before);
        assert!(heap.get(&garbage).is_ok());
        heap.collect(vec![env]);
        assert!(heap.get(&child).is_ok());
        assert!(heap.get(&garbage).is_err());
        assert_eq!(heap.live, 2);
    }

    #[test]
    fn interrupted_trace_keeps_objects_and_retry_ignores_partial_marks() {
        let mut heap = Heap::new(2000, 2_000_000);
        let leaf = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let mut chain = leaf.clone();
        for _ in 0..500 {
            chain = heap.alloc(Object::Pair(chain, Value::Nil, false)).unwrap();
        }
        let garbage = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let initial = (heap.live, heap.bytes, heap.collections, heap.free.len());
        let token = crate::Cancellation::after_polls(5).0;
        let error = heap
            .collect_with_code(
                vec![chain.clone()].into(),
                Worklist::new(),
                &[],
                Some(&token),
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert!(
            heap.collection.is_none(),
            "synchronous failure retained its scratch queues"
        );
        assert!(
            heap.slots
                .iter()
                .any(|slot| slot.mark_epoch == heap.mark_epoch && slot.mark_epoch != 0)
        );
        assert_eq!(
            (heap.live, heap.bytes, heap.collections, heap.free.len()),
            initial
        );
        assert!(heap.get(&garbage).is_ok());
        heap.collect(vec![leaf.clone()]);
        assert!(heap.get(&leaf).is_ok());
        assert!(heap.get(&chain).is_err());
        assert!(heap.get(&garbage).is_err());
        assert_eq!(heap.live, 1);
    }

    #[test]
    fn long_function_trace_can_cancel_without_committing_a_sweep() {
        let mut heap = Heap::new(8, 4096);
        let old = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let program = [crate::compiler::Function {
            code: vec![crate::compiler::Op::Return; 8192].into(),
            ..Default::default()
        }];
        let token = crate::Cancellation::after_polls(8).0;
        let error = heap
            .collect_with_code(Worklist::new(), vec![0].into(), &program, Some(&token))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert!(heap.get(&old).is_ok());
        assert_eq!(heap.collections, 0);
        assert_eq!(
            heap.collect_with_code(Worklist::new(), vec![0].into(), &program, None)
                .unwrap(),
            [true]
        );
        assert!(heap.get(&old).is_err());
    }

    #[test]
    fn interrupted_epoch_wrap_never_reuses_stale_marks() {
        let mut heap = Heap::new(256, 1_000_000);
        for _ in 0..192 {
            heap.alloc(Object::Pair(Value::Nil, Value::Nil, false))
                .unwrap();
        }
        let survivor = Value::Object(191);
        heap.mark_epoch = u32::MAX;
        for slot in &mut heap.slots {
            slot.mark_epoch = 1;
        }
        let token = crate::Cancellation::after_polls(3).0;
        let error = heap
            .collect_with_code(
                vec![survivor.clone()].into(),
                Worklist::new(),
                &[],
                Some(&token),
            )
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(heap.mark_epoch, u32::MAX);
        assert_eq!(heap.live, 192);
        assert_eq!(heap.slots[0].mark_epoch, 0);
        assert_eq!(heap.slots[191].mark_epoch, 1);
        heap.collect(vec![survivor.clone()]);
        assert_eq!(heap.mark_epoch, 1);
        assert_eq!(heap.live, 1);
        assert!(heap.get(&survivor).is_ok());
    }

    #[test]
    fn binding_growth_charges_only_new_names_and_preserves_state_on_rejection() {
        let mut heap = Heap::new(8, 16384);
        let env = heap
            .alloc(Object::Env {
                parent: None,
                bindings: EnvBindings::default(),
            })
            .unwrap();
        let initial = heap.bytes;
        let name = "变量";
        let logical = Object::binding_logical_bytes(name);
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: logical as u64,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..crate::ResourceLimits::default()
        })
        .unwrap();
        heap.budget = Some(budget.clone());
        heap.max_bytes = initial + Object::binding_bytes(name) - 1;
        assert_eq!(
            heap.set_binding(&env, name, None).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(budget.usage().allocation_bytes, 0);
        assert_eq!(heap.bytes, initial);
        heap.max_bytes += 1;
        heap.set_binding(&env, name, None).unwrap();
        let full = heap.bytes;
        assert_eq!(full, heap.max_bytes);
        heap.set_binding(&env, name, Some(Value::Boolean(true)))
            .unwrap();
        heap.max_bytes = 16384;
        assert_eq!(
            heap.set_binding(&env, "more", None).unwrap_err().kind,
            ErrorKind::Resource
        );
        let object = heap.get(&env).unwrap();
        assert_eq!(heap.bytes, full);
        assert_eq!(object.bytes(), full);
        assert_eq!(budget.usage().allocation_bytes, logical as u64);
        let Object::Env { bindings, .. } = object else {
            unreachable!()
        };
        assert_eq!(bindings.iter().count(), 1);
        assert_eq!(bindings.get(name), Some(&Some(Value::Boolean(true))));
    }
    #[test]
    fn sweeping_many_unreachable_slots_never_grows_the_free_list() {
        let mut heap = Heap::new(100_000, 64 << 20);
        let survivor = heap
            .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
            .unwrap();
        for count in [4096, 8192, 16384] {
            for _ in 0..count {
                heap.alloc(Object::Eof).unwrap();
            }
            let capacity = heap.free.capacity();
            heap.collect(vec![survivor.clone()]);
            assert_eq!(heap.free.capacity(), capacity);
            assert_eq!(heap.live, 1);
            assert!(matches!(heap.get(&survivor).unwrap(), Object::Pair(..)));
            let reused = heap.alloc(Object::Eof).unwrap();
            heap.collect(vec![survivor.clone(), reused.clone()]);
            assert_eq!(heap.free.capacity(), capacity);
            assert_eq!(heap.live, 2);
            assert!(matches!(heap.get(&reused).unwrap(), Object::Eof));
        }
        let capacity = heap.free.capacity();
        heap.collect(Vec::new());
        assert_eq!(heap.free.capacity(), capacity);
        assert_eq!(heap.live, 0);
    }

    #[test]
    fn managed_vector_success_transfers_last_object_edge_without_copying() {
        let mut heap = Heap::new(16, 1 << 20);
        let child = heap
            .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
            .unwrap();
        let mut values = vec![Value::Nil; 4096];
        values[4095] = child.clone();
        let pointer = values.as_ptr();
        let vector = heap.alloc_vector(&mut values, true).unwrap();
        heap.collect(vec![vector.clone()]);
        assert!(heap.get(&child).is_ok());
        let Object::Vector(stored, true) = heap.get(&vector).unwrap() else {
            panic!()
        };
        assert_eq!(stored.as_ptr(), pointer);
        assert_eq!(stored[4095], child);
        heap.collect(Vec::new());
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }

    #[test]
    fn managed_vector_rejection_is_atomic_for_limits_budget_and_reused_slots() {
        for reused in [false, true] {
            for failure in 0..3 {
                let mut heap = Heap::new(8, 1 << 20);
                let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
                    allocation_bytes: 1,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                    ..Default::default()
                })
                .unwrap();
                budget.allocate(1).unwrap();
                if reused {
                    heap.alloc(Object::Eof).unwrap();
                    heap.collect(Vec::new());
                }
                let marker = triomphe::Arc::<str>::from("atomic-vector");
                let mut values = vec![Value::Symbol(marker.clone().into()); 4096];
                let pointer = values.as_ptr();
                let capacity = values.capacity();
                match failure {
                    0 => heap.max_objects = 0,
                    1 => heap.max_bytes = 0,
                    _ => heap.budget = Some(budget.clone()),
                }
                let before = (heap.live, heap.bytes, heap.free.clone(), heap.slots.len());
                let usage = budget.usage();
                for _ in 0..2 {
                    assert_eq!(
                        heap.alloc_vector(&mut values, true).unwrap_err().kind,
                        ErrorKind::Resource
                    );
                    assert_eq!(values.as_ptr(), pointer);
                    assert_eq!(values.capacity(), capacity);
                    assert_eq!(values.len(), 4096);
                    assert_eq!(triomphe::Arc::strong_count(&marker), 4097);
                    assert_eq!(
                        (heap.live, heap.bytes, heap.free.clone(), heap.slots.len()),
                        before
                    );
                    assert_eq!(budget.usage(), usage);
                }
                heap.max_objects = 8;
                heap.max_bytes = 1 << 20;
                heap.budget = None;
                let value = heap.alloc_vector(&mut values, false).unwrap();
                assert!(values.is_empty());
                let Object::Vector(stored, mutable) = heap.get(&value).unwrap() else {
                    panic!()
                };
                assert!(!mutable);
                assert_eq!(
                    stored.as_ptr(),
                    pointer,
                    "publication must not clone the payload"
                );
                heap.collect(vec![value]);
                assert_eq!(triomphe::Arc::strong_count(&marker), 4097);
                heap.collect(Vec::new());
                assert_eq!(triomphe::Arc::strong_count(&marker), 1);
                assert_eq!((heap.live, heap.bytes), (0, 0));
            }
        }
    }

    #[test]
    fn scalar_fill_sweep_and_reuse() {
        let mut heap = Heap::new(32, 1 << 20);
        let value = heap.alloc(Object::Bytevector(vec![1; 513], true)).unwrap();
        heap.writable_bytes(&value).unwrap()[0] = 4;
        heap.commit_scalar_fill(&value).unwrap();
        assert!(heap.scalar_fill.is_some());
        heap.collect(vec![]);
        assert!(heap.scalar_fill.is_none());
        assert_eq!((heap.live, heap.bytes), (0, 0));
        let next = heap.alloc(Object::String(vec!['x'; 513], true)).unwrap();
        assert_eq!(next, value);
        assert!(!heap.advance_scalar_fill());
    }
    #[test]
    fn scalar_fill_per_page_and_alias_visibility() {
        use crate::{RunState, Vm};
        for kind in ["string", "bytevector"] {
            for cancel in [false, true] {
                let mut vm = Vm::default();
                let (initial, new, source) = if kind == "string" {
                    ("#\\a", "#\\x1f642", "(string-ref x 1024)")
                } else {
                    ("0", "-1", "(bytevector-u8-ref x 1024)")
                };
                let setup = alloc::format!(
                    "(define x (make-{kind} 1025 {initial})) (define alias x) (define after #f) (vector x x)"
                );
                let out = vm.eval(&setup).unwrap();
                let root = out.objects[0].clone();
                let expected = vm
                    .eval(&alloc::format!(
                        "(let ((x (make-{kind} 1025 {new}))) (vector x x))"
                    ))
                    .unwrap()
                    .values[0]
                    .clone();
                vm.start(&alloc::format!(
                    "(begin ({kind}-fill! x {new}) (set! after #t))"
                ))
                .unwrap();
                for _ in 0..4096 {
                    if vm.heap.scalar_fill.is_some() {
                        break;
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                let (id, _) = vm.heap.scalar_fill.unwrap();
                let before = vm.statistics().instructions;
                for start in [256, 512, 768, 1024] {
                    assert_eq!(vm.heap.scalar_fill, Some((id, start)));
                    assert_eq!(vm.statistics().instructions, before);
                    vm.try_collect_garbage().unwrap();
                    assert_eq!(vm.write_value(&root).unwrap(), expected);
                    assert_eq!(vm.export_value(&root).unwrap().write(), expected);
                    let raw = vm.heap.get(&Value::Object(id)).unwrap();
                    match raw {
                        Object::String(data, _) => assert_eq!(
                            data.iter().take_while(|&&x| x == '\u{1f642}').count(),
                            start
                        ),
                        Object::Bytevector(data, _) => {
                            assert_eq!(data.iter().take_while(|&&x| x == 255).count(), start)
                        }
                        _ => panic!(),
                    }
                    if cancel && start == 512 {
                        vm.cancel();
                        assert_eq!(
                            vm.run_slice(1).unwrap_err().kind,
                            crate::ErrorKind::Cancelled
                        );
                        assert_eq!(
                            vm.write_value(&root).unwrap_err().kind,
                            crate::ErrorKind::Cancelled
                        );
                        vm.set_cancellation(crate::Cancellation::default()).unwrap();
                        assert_eq!(
                            vm.write_value(&root).unwrap_err().kind,
                            crate::ErrorKind::Cancelled
                        );
                        vm.start("42").unwrap();
                        assert_eq!(vm.write_value(&root).unwrap(), expected);
                        while vm.is_running() {
                            vm.run_slice(32).unwrap();
                        }
                        break;
                    }
                    assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                }
                if !cancel {
                    assert!(vm.heap.scalar_fill.is_none());
                    while vm.is_running() {
                        vm.run_slice(32).unwrap();
                    }
                }
                let query = alloc::format!(
                    "(and (eq? x alias) (eq? after {}) (equal? {source} {}))",
                    if cancel { "#f" } else { "#t" },
                    if kind == "string" { new } else { "255" }
                );
                assert_eq!(vm.eval(&query).unwrap().values, ["#t"]);
            }
        }
    }
    #[test]
    fn rejected_slot_allocation_preserves_budget_and_free_slots() {
        let mut heap = Heap::new(8, 16384);
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 32,
            source_bytes: 0,
            snapshot_bytes: 0,
            work_units: 100,
        })
        .unwrap();
        heap.budget = Some(budget.clone());
        let first = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, true))
            .unwrap();
        let before = (
            heap.bytes,
            heap.live,
            heap.slots.len(),
            heap.slots.capacity(),
        );
        let usage = budget.usage();
        assert_eq!(
            heap.alloc(Object::Eof).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(
            (
                heap.bytes,
                heap.live,
                heap.slots.len(),
                heap.slots.capacity()
            ),
            before
        );
        assert_eq!(budget.usage(), usage);
        heap.collect(Vec::new());
        assert_eq!(heap.free.len(), 1);
        assert_eq!(
            heap.alloc(Object::Eof).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(heap.free.len(), 1);
        assert_eq!((heap.bytes, heap.live), (0, 0));
        assert_eq!(budget.usage(), usage);
        heap.budget = None;
        assert_eq!(heap.alloc(Object::Eof).unwrap(), first);
    }

    #[test]
    fn indexed_mark_cursors_trace_last_children_and_record_descriptors() {
        for kind in 0..4 {
            let mut heap = Heap::new(100_000, 64 << 20);
            let descriptor = heap
                .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
                .unwrap();
            let leaf = heap
                .alloc(Object::Pair(Value::Boolean(false), Value::Nil, true))
                .unwrap();
            let mut fields = vec![Value::Nil; 65536];
            fields[65535] = leaf.clone();
            let object = match kind {
                0 => Object::Vector(fields.into(), true),
                1 => Object::CaseClosure(fields),
                2 => Object::Condition(fields),
                _ => Object::Record(descriptor.clone(), fields),
            };
            let root = heap.alloc(object).unwrap();
            heap.collect(vec![root]);
            assert!(heap.get(&leaf).is_ok());
            assert_eq!(heap.get(&descriptor).is_ok(), kind == 3);
            assert_eq!(heap.live, if kind == 3 { 3 } else { 2 });
            heap.collect(Vec::new());
            assert_eq!(heap.live, 0);
        }
    }

    #[test]
    fn indexed_mark_cursors_terminate_wide_cycles_and_trace_deep_chains() {
        let mut heap = Heap::new(100_000, 64 << 20);
        let cycle = heap
            .alloc(Object::Vector(vec![Value::Nil; 65536].into(), true))
            .unwrap();
        let mut fields = vec![Value::Nil; 65536];
        fields[65535] = cycle.clone();
        heap.replace(&cycle, Object::Vector(fields.into(), true))
            .unwrap();
        let mut root = cycle;
        for _ in 0..20000 {
            root = heap.alloc(Object::Vector(vec![root].into(), true)).unwrap();
        }
        heap.collect(vec![root]);
        assert_eq!(heap.live, 20001);
        heap.collect(Vec::new());
        assert_eq!(heap.live, 0);
    }

    #[test]
    fn symbol_values_share_immutable_names_and_compare_by_content() {
        use triomphe::Arc;
        let name: Arc<str> = "long-symbol".repeat(4096).into();
        let value = Value::Symbol(name.clone().into());
        let values = vec![value.clone(); 4096];
        for copy in &values {
            let Value::Symbol(copy) = copy else {
                unreachable!()
            };
            assert!(SymbolName::ptr_eq(&name.clone().into(), copy));
        }
        let distinct: Arc<str> = name.to_string().into();
        assert!(!Arc::ptr_eq(&name, &distinct));
        assert_eq!(value, Value::Symbol(distinct.into()));
        drop(values);
        assert_eq!(Arc::count(&name), 2);
    }
    #[test]
    fn source_metadata_follows_object_identity_and_reclaimed_slots_are_clean() {
        let mut heap = Heap::new(8, 16384);
        let pair = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, true))
            .unwrap();
        let source = crate::SourceText::new("template.ss", "(a)");
        let span = source.span(0, 3);
        let bare = heap.bytes;
        heap.set_source(&pair, Some(&span)).unwrap();
        let sourced = heap.bytes;
        assert!(sourced > bare);
        assert_eq!(heap.source(&pair), Some(&span));
        heap.replace(&pair, Object::Pair(Value::Boolean(true), Value::Nil, true))
            .unwrap();
        assert_eq!(heap.bytes, sourced);
        assert_eq!(heap.source(&pair), Some(&span));
        heap.collect(vec![pair.clone()]);
        assert_eq!(heap.source(&pair), Some(&span));
        heap.collect(Vec::new());
        assert_eq!(heap.bytes, 0);
        let reused = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, true))
            .unwrap();
        assert_eq!(reused, pair);
        assert!(heap.source(&reused).is_none());
        assert_eq!(heap.bytes, bare);
    }

    #[test]
    fn source_metadata_retries_first_attachment_and_updates_the_existing_box() {
        extern crate std;
        let mut heap = Heap::new(16, 8192);
        let pair = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, false))
            .unwrap();
        let text = crate::SourceText::new("source.ss", "first second");
        let first = text.span(0, 5);
        let second = text.span(6, 12);
        let before = heap.bytes;
        let charge = core::mem::size_of::<crate::SourceSpan>() + 32;
        let budget = crate::resources::ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: charge as u64,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        heap.budget = Some(budget.clone());
        // The external allocator probe can deny the first box on this thread.
        if std::env::var_os("PARROT_TEST_SOURCE_BOX_DENIED").is_some() {
            let error = heap.set_source(&pair, Some(&first)).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(heap.bytes, before);
            assert_eq!(budget.usage().allocation_bytes, 0);
            assert!(heap.source(&pair).is_none());
        }
        heap.set_source(&pair, Some(&first)).unwrap();
        let address = core::ptr::from_ref(heap.source(&pair).unwrap());
        heap.set_source(&pair, Some(&second)).unwrap();
        assert_eq!(address, core::ptr::from_ref(heap.source(&pair).unwrap()));
        assert_eq!(heap.source(&pair), Some(&second));
        assert_eq!(budget.usage().allocation_bytes, charge as u64);
        assert_eq!(heap.bytes, before + charge);
        heap.collect(Vec::new());
        assert_eq!(heap.bytes, 0);
    }
    #[test]
    fn collector_traces_and_reclaims_cycles() {
        let mut heap = Heap::new(8, 16384);
        let pair = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, true))
            .unwrap();
        heap.replace(&pair, Object::Pair(pair.clone(), pair.clone(), true))
            .unwrap();
        heap.collect(vec![pair.clone()]);
        assert_eq!(heap.live, 1);
        assert!(heap.get(&pair).is_ok());
        heap.collect(Vec::new());
        assert_eq!(heap.live, 0);
        assert_eq!(heap.bytes, 0);
        for _ in 0..20 {
            heap.alloc(Object::Pair(Value::Nil, Value::Nil, true))
                .unwrap();
            heap.collect(Vec::new());
        }
        assert_eq!(heap.slots.len(), 1);
    }
    #[test]
    fn rejected_replacement_keeps_original() {
        let mut heap = Heap::new(8, 1024);
        let value = heap.alloc(Object::String(vec!['x'], true)).unwrap();
        let before = heap.bytes;
        assert_eq!(
            heap.replace(&value, Object::String(vec!['y'; 1000], true))
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        assert_eq!(heap.bytes, before);
        assert!(matches!(heap.get(&value).unwrap(),Object::String(s,_) if s==&vec!['x']));
    }
}
