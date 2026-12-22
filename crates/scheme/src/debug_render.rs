use super::*;
use core::fmt::Write;

pub(super) struct Text {
    pub(super) value: String,
    pub(super) units: usize,
}
impl Text {
    pub(super) fn new() -> Self {
        Self {
            value: String::new(),
            units: 0,
        }
    }
    fn push(&mut self, text: &str) {
        self.units += text.encode_utf16().count();
        self.value.push_str(text);
    }
    pub(super) fn append(&mut self, args: core::fmt::Arguments<'_>) -> Result<()> {
        self.write_fmt(args)
            .map_err(|_| Error::allocation_failed("Cannot format debug output"))
    }
    pub(super) fn opcode(&mut self, args: core::fmt::Arguments<'_>) -> Result<()> {
        // 只转换指令。单个 Unicode 标量可能展开为多个大写字符。
        struct Upper<'a>(&'a mut Text);
        impl Write for Upper<'_> {
            fn write_str(&mut self, text: &str) -> core::fmt::Result {
                for ch in text.chars().flat_map(char::to_uppercase) {
                    self.0.write_char(ch)?;
                }
                Ok(())
            }
        }
        Upper(self)
            .write_fmt(args)
            .map_err(|_| Error::allocation_failed("Cannot format debug instruction"))
    }
    fn finish(mut self, limit: usize) -> String {
        if self.units > limit {
            let mut units = 0;
            let boundary = self
                .value
                .char_indices()
                .find_map(|(offset, scalar)| {
                    units += scalar.len_utf16();
                    (units > limit - 3).then_some(offset)
                })
                .unwrap_or(self.value.len());
            self.value.truncate(boundary);
            self.value.push_str("...");
        }
        self.value
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        self.value
            .try_reserve(value.len())
            .map_err(|_| core::fmt::Error)?;
        self.push(value);
        Ok(())
    }
}

pub(super) fn preview(vm: &Vm, value: &Value) -> Option<String> {
    let mut renderer = Preview {
        vm,
        text: Text::new(),
        seen: Vec::new(),
        nodes: 0,
    };
    renderer.visit(value, 0).ok()?;
    Some(renderer.text.finish(512))
}

struct Preview<'a> {
    vm: &'a Vm,
    text: Text,
    // At most 128 visited nodes. Their insertion order is also the displayed reference number.
    seen: Vec<usize>,
    nodes: usize,
}
impl Preview<'_> {
    fn full(&self) -> bool {
        self.nodes >= 128 || self.text.units >= 509
    }
    fn reference(&mut self, id: usize) -> core::result::Result<Option<usize>, core::fmt::Error> {
        if let Some(index) = self.seen.iter().position(|&old| old == id) {
            return Ok(Some(index + 1));
        }
        self.seen.try_reserve(1).map_err(|_| core::fmt::Error)?;
        self.seen.push(id);
        Ok(None)
    }
    fn visit(&mut self, value: &Value, depth: usize) -> core::fmt::Result {
        if self.full() || depth >= 16 {
            return self.text.write_str("...");
        }
        self.nodes += 1;
        let object = self.vm.heap.get_optional(value);
        if matches!(
            object,
            Some(Object::Pair(..) | Object::PagedPair | Object::Vector(..))
        ) {
            let Value::Object(id) = value else {
                unreachable!()
            };
            if let Some(old) = self.reference(*id)? {
                return write!(self.text, "#<ref:{old}>");
            }
        }
        match object {
            Some(Object::Pair(..) | Object::PagedPair) => {
                self.text.write_str("(")?;
                let mut tail = value.clone();
                let mut first = true;
                while let Some((car, cdr, _)) = self.vm.heap.pair_fields(&tail) {
                    if !first {
                        if self.full() {
                            self.text.write_str(" ...")?;
                            tail = Value::Nil;
                            break;
                        }
                        let Value::Object(id) = tail else {
                            unreachable!()
                        };
                        if let Some(old) = self.reference(id)? {
                            write!(self.text, " . #<ref:{old}>")?;
                            tail = Value::Nil;
                            break;
                        }
                        self.nodes += 1;
                        self.text.write_str(" ")?;
                    }
                    self.visit(car, depth + 1)?;
                    tail = cdr;
                    first = false;
                }
                if tail != Value::Nil {
                    self.text.write_str(" . ")?;
                    self.visit(&tail, depth + 1)?;
                }
                self.text.write_str(")")
            }
            Some(Object::Vector(values, _)) => {
                self.text.write_str("#(")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        self.text.write_str(" ")?;
                    }
                    if self.full() {
                        self.text.write_str("...")?;
                        break;
                    }
                    self.visit(value, depth + 1)?;
                }
                self.text.write_str(")")
            }
            Some(Object::Bytevector(bytes, _)) => {
                self.text.write_str("#vu8(")?;
                for (index, byte) in bytes.iter().take(64).enumerate() {
                    if index > 0 {
                        self.text.write_str(" ")?;
                    }
                    write!(self.text, "{byte}")?;
                }
                if bytes.len() > 64 {
                    self.text.write_str(" ...")?;
                }
                self.text.write_str(")")
            }
            Some(Object::String(chars, _)) => {
                self.text.write_char('"')?;
                for &ch in chars.iter().take(128) {
                    match ch {
                        '"' => self.text.write_str("\\\"")?,
                        '\\' => self.text.write_str("\\\\")?,
                        '\n' => self.text.write_str("\\n")?,
                        '\r' => self.text.write_str("\\r")?,
                        '\t' => self.text.write_str("\\t")?,
                        c if c.is_control() || c == '\u{2028}' => {
                            write!(self.text, "\\x{:x};", c as u32)?
                        }
                        c => self.text.write_char(c)?,
                    }
                }
                self.text.write_char('"')?;
                if chars.len() > 128 {
                    self.text.write_str("...")?;
                }
                Ok(())
            }
            Some(Object::Number(number)) => self.number(number, depth),
            _ => self.scalar(value, object),
        }
    }
    fn number(&mut self, number: &Number, depth: usize) -> core::fmt::Result {
        fn bits(value: &num_bigint::BigInt) -> u64 {
            let magnitude = value.bits();
            if value.sign() == num_bigint::Sign::Minus
                && value.trailing_zeros() == magnitude.checked_sub(1)
            {
                magnitude - 1
            } else {
                magnitude
            }
        }
        match number {
            Number::Exact(value) if value.is_integer() && bits(value.numer()) > 1024 => {
                write!(self.text, "#<integer bits={}>", bits(value.numer()))
            }
            Number::Exact(value) if bits(value.numer()).max(bits(value.denom())) > 1024 => {
                self.text.write_str("#<large-rational>")
            }
            Number::Complex(parts) => {
                self.number_component(&parts.0, depth + 1)?;
                self.text.write_str(" + ")?;
                self.number_component(&parts.1, depth + 1)?;
                self.text.write_str("i")
            }
            _ => {
                let value = number
                    .write_checked(10, None, &mut |_, _| Ok(()))
                    .map_err(|_| core::fmt::Error)?;
                self.text.write_str(&value)
            }
        }
    }
    fn number_component(&mut self, number: &Number, depth: usize) -> core::fmt::Result {
        if self.full() || depth >= 16 {
            return self.text.write_str("...");
        }
        self.nodes += 1;
        self.number(number, depth)
    }
    fn scalar(&mut self, value: &Value, object: Option<&Object>) -> core::fmt::Result {
        let text = match value {
            Value::Unspecified => "#<unspecified>",
            Value::Nil => "()",
            Value::Boolean(true) => "#t",
            Value::Boolean(false) => "#f",
            Value::Character(c) => return write!(self.text, "#\\x{:x}", *c as u32),
            Value::Symbol(name) => {
                let units = name.encode_utf16().count();
                if units > 128 {
                    return write!(self.text, "#<symbol length={units}>");
                }
                let name: &str = name;
                if name.is_empty() {
                    return self.text.write_str("#<Sym>");
                }
                let plain = name.chars().next().is_some_and(crate::reader::initial)
                    || matches!(name, "+" | "-" | "...")
                    || name.starts_with("->");
                if plain && name.chars().skip(1).all(crate::reader::subsequent) {
                    return self.text.write_str(name);
                }
                for ch in name.chars() {
                    write!(self.text, "\\x{:x};", ch as u32)?;
                }
                return Ok(());
            }
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => "#<procedure>",
            Value::Object(_) => match object {
                Some(Object::HostReference(reference)) => {
                    return write!(self.text, "#<host:{}>", reference.type_name());
                }
                Some(
                    Object::Closure { .. }
                    | Object::CaseClosure(_)
                    | Object::Continuation(_)
                    | Object::Native(_),
                ) => "#<procedure>",
                Some(Object::Hashtable(_)) => "#<hashtable>",
                Some(
                    Object::EvaluationEnvironment(_)
                    | Object::Env { .. }
                    | Object::LexicalEnv { .. },
                ) => "#<environment>",
                Some(Object::Port(_)) => "#<port>",
                Some(Object::RecordType(_)) => "#<record-type>",
                Some(Object::Record(..)) => "#<record>",
                Some(Object::ConstructorDescriptor { .. }) => "#<record-constructor-descriptor>",
                Some(Object::Condition(_)) => "#<condition>",
                Some(Object::Promise { .. }) => "#<promise>",
                Some(Object::Enumeration { .. }) => "#<enum-set>",
                Some(Object::Eof) => "#<eof>",
                Some(Object::Codec(_)) => "#<codec>",
                Some(Object::Transcoder(_)) => "#<transcoder>",
                Some(Object::Syntax(_)) => "#<syntax>",
                Some(Object::VariableTransformer(_)) => "#<variable-transformer>",
                Some(Object::PortPosition { .. }) => "#<custom-port-position>",
                Some(_) => "#<object>",
                None => "#<expired>",
            },
        };
        self.text.write_str(text)
    }
}

pub(super) fn describe(vm: &Vm, value: &Value) -> Result<String> {
    let mut inspector = Inspector {
        vm,
        text: Text::new(),
        seen: Vec::new(),
        nodes: 0,
    };
    inspector
        .visit(value, format_args!("value"), 0)
        .map_err(|_| Error::allocation_failed("Debug inspection allocation failed"))?;
    Ok(inspector.text.finish(32768))
}

struct Inspector<'a> {
    vm: &'a Vm,
    text: Text,
    seen: Vec<Value>,
    nodes: usize,
}
impl<'a> Inspector<'a> {
    fn visit(
        &mut self,
        value: &Value,
        label: core::fmt::Arguments<'_>,
        depth: usize,
    ) -> core::fmt::Result {
        self.nodes += 1;
        if self.nodes > 128 || self.text.units > 32768 {
            return Ok(());
        }
        for _ in 0..depth {
            self.text.write_str("  ")?;
        }
        write!(self.text, "{label}: ")?;
        // Heap identity is stable during this read-only traversal. Immediate characters
        // have no allocation identity in the Rust value representation.
        let previous = self
            .seen
            .iter()
            .position(|old| !matches!(value, Value::Character(_)) && old == value);
        if let Some(index) = previous {
            writeln!(self.text, "#ref {}", index + 1)?;
            return Ok(());
        }
        self.seen.try_reserve(1).map_err(|_| core::fmt::Error)?;
        self.seen.push(value.clone());
        let class = self.class(value);
        write!(self.text, "#{} {}", self.seen.len(), class)?;
        if depth >= 5 {
            self.text.write_str(" ...\n")?;
            return Ok(());
        }
        match self.vm.heap.get_optional(value) {
            Some(Object::Pair(..) | Object::PagedPair) => {
                let (car, cdr, _) = self.vm.heap.pair_fields(value).expect("pair fields");
                self.text.write_str("\n")?;
                self.visit(car, format_args!("car"), depth + 1)?;
                self.visit(&cdr, format_args!("cdr"), depth + 1)?;
            }
            Some(Object::Vector(values, _)) => {
                writeln!(self.text, " length={}", values.len())?;
                for (index, value) in values.iter().take(32).enumerate() {
                    self.visit(value, format_args!("[{index}]"), depth + 1)?;
                }
            }
            Some(Object::Record(rtd, fields)) => {
                if let Some(Object::RecordType(rtd)) = self.vm.heap.get_optional(rtd) {
                    let end = rtd
                        .name
                        .char_indices()
                        .nth(32768)
                        .map_or(rtd.name.len(), |(index, _)| index);
                    self.text.write_str(" type=")?;
                    self.text.write_str(&rtd.name[..end])?;
                    self.text.write_str(if rtd.opaque {
                        " opaque=true\n"
                    } else {
                        " opaque=false\n"
                    })?;
                } else {
                    self.text.write_str("\n")?;
                }
                for (index, value) in fields.iter().take(32).enumerate() {
                    self.visit(value, format_args!("field[{index}]"), depth + 1)?;
                }
            }
            Some(Object::Hashtable(table)) => {
                writeln!(
                    self.text,
                    " size={} mutable={} revision={}",
                    table.debug_entries().len(),
                    table.debug_mutable(),
                    table.debug_revision()
                )?;
                for (index, (_, key, value)) in table.debug_entries().iter().take(32).enumerate() {
                    self.visit(key, format_args!("key[{index}]"), depth + 1)?;
                    self.visit(value, format_args!("value[{index}]"), depth + 1)?;
                }
            }
            Some(Object::Port(port)) => {
                writeln!(
                    self.text,
                    " input={} output={} textual={} closed={}",
                    port.input, port.output, port.textual, port.closed
                )?;
            }
            _ => {
                self.text.write_str(" ")?;
                let preview = preview(self.vm, value).ok_or(core::fmt::Error)?;
                self.text.write_str(&preview)?;
                self.text.write_str("\n")?;
            }
        }
        Ok(())
    }
    fn class(&self, value: &Value) -> &'static str {
        match value {
            Value::Unspecified | Value::Nil => "Marker",
            Value::Boolean(_) => "Bool",
            Value::Character(_) => "Chr",
            Value::Symbol(_) => "Sym",
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => "Procedure",
            Value::Object(_) => match self.vm.heap.get(value) {
                Ok(Object::Number(Number::Exact(value))) => {
                    if value.is_integer() {
                        "Int"
                    } else {
                        "Rat"
                    }
                }
                Ok(Object::Number(Number::Inexact(_))) => "Real",
                Ok(Object::Number(Number::Complex(_))) => "Cpx",
                Ok(Object::String(..)) => "Str",
                Ok(Object::Pair(..) | Object::PagedPair) => "Pair",
                Ok(Object::Vector(..)) => "Vec",
                Ok(Object::Bytevector(..)) => "Bytes",
                Ok(Object::Record(..)) => "Instance",
                Ok(Object::RecordType(_)) => "Type",
                Ok(Object::Hashtable(_)) => "Table",
                Ok(Object::Port(port)) => {
                    if let Some(backing) = &port.backing {
                        if matches!(self.vm.heap.get(backing), Ok(Object::Port(raw)) if raw.custom.is_some())
                        {
                            "CallbackTranscoded"
                        } else {
                            "Transcoded"
                        }
                    } else if port.file.is_some() {
                        "FilePort"
                    } else if port.host.is_some() {
                        #[cfg(feature = "std")]
                        if self.vm.owned_channels.is_some() {
                            return "AsyncStreamPorts";
                        }
                        "StreamPorts"
                    } else if port.custom.is_some() {
                        "CustomPorts"
                    } else {
                        "Memory"
                    }
                }
                Ok(Object::Closure { .. }) => "Closure",
                Ok(Object::CaseClosure(_)) => "CaseClosure",
                Ok(Object::Eof) => "Marker",
                Ok(Object::Condition(_)) => "Condition",
                _ => "Value",
            },
        }
    }
}
