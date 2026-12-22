use super::Vm;
use crate::resources::ResourceBudget;
use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
};
use alloc::{string::String, vec::Vec};

const OUTPUT_UNITS: usize = 1_048_576;
const WORK_ITEMS: usize = 4_194_304;

enum Work {
    Item(Value, bool),
    Text(&'static str),
    Leave(usize),
    Vector(Value, usize),
}

struct Output<'a> {
    vm: &'a Vm,
    storage: Option<&'a ResourceBudget>,
    limit_error: ErrorKind,
    text: String,
    units: usize,
}
impl Output<'_> {
    fn character(&mut self, c: char) -> Result<()> {
        self.vm.charge_work(1)?;
        if c.len_utf16() > OUTPUT_UNITS - self.units {
            return Err(Error::try_message(
                self.limit_error,
                "Printed value exceeds output limit",
            ));
        }
        let required = self.text.len() + c.len_utf8();
        if required > self.text.capacity() {
            let capacity = required.max(self.text.capacity().saturating_mul(2)).max(8);
            if let Some(budget) = self.storage {
                budget.allocate((capacity - self.text.capacity()) as u64)?;
            }
            self.text
                .try_reserve_exact(capacity - self.text.len())
                .map_err(|_| Error::allocation_failed("Printer output allocation failed"))?;
        }
        self.text.push(c);
        self.units += c.len_utf16();
        Ok(())
    }
    fn append(&mut self, text: &str) -> Result<()> {
        for c in text.chars() {
            self.character(c)?;
        }
        Ok(())
    }
    fn hex_scalar(&mut self, c: char) -> Result<()> {
        let n = u32::from(c);
        let digits = (u32::BITS - n.leading_zeros()).div_ceil(4).max(1);
        for i in (0..digits).rev() {
            let digit = (n >> (4 * i)) & 15;
            self.character(char::from_digit(digit, 16).unwrap())?;
        }
        Ok(())
    }
    fn escape(&mut self, c: char) -> Result<()> {
        self.append("\\x")?;
        self.hex_scalar(c)?;
        self.character(';')
    }
}
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}

// Keep shallow paths inline; deep graphs use one bit per heap slot.
#[derive(Default)]
pub(super) struct ActivePath {
    shallow: [usize; 8],
    depth: usize,
    bits: Vec<usize>,
    page_bits: Vec<usize>,
}
impl ActivePath {
    pub(super) fn enter(
        &mut self,
        id: usize,
        budget: Option<&ResourceBudget>,
        cycle_message: &'static str,
    ) -> Result<()> {
        let inline = self.depth.min(self.shallow.len());
        let bits = if id & crate::heap::PAGE_TAG == 0 {
            &mut self.bits
        } else {
            &mut self.page_bits
        };
        let word = (id & !crate::heap::PAGE_TAG) / usize::BITS as usize;
        let mask = 1usize << (id % usize::BITS as usize);
        if self.shallow[..inline].contains(&id)
            || bits.get(word).is_some_and(|bits| bits & mask != 0)
        {
            return Err(assertion(cycle_message));
        }
        let extra_words = if inline == self.shallow.len() && word >= bits.len() {
            (word + 1).max(bits.len().saturating_mul(2)) - bits.len()
        } else {
            0
        };
        if let Some(budget) = budget {
            budget.allocate(extra_words.saturating_mul(size_of::<usize>()).max(32) as u64)?;
        }
        if inline < self.shallow.len() {
            self.shallow[inline] = id;
        } else {
            if extra_words != 0 {
                bits.try_reserve_exact(extra_words)
                    .map_err(|_| Error::allocation_failed("Printer path allocation failed"))?;
                bits.resize(bits.len() + extra_words, 0);
            }
            bits[word] |= mask;
        }
        self.depth += 1;
        Ok(())
    }
    pub(super) fn leave(&mut self, id: usize) {
        self.depth -= 1;
        if self.depth >= self.shallow.len() {
            let bits = if id & crate::heap::PAGE_TAG == 0 {
                &mut self.bits
            } else {
                &mut self.page_bits
            };
            bits[(id & !crate::heap::PAGE_TAG) / usize::BITS as usize] &=
                !(1usize << (id % usize::BITS as usize));
        } else {
            debug_assert_eq!(self.shallow[self.depth], id);
        }
    }
}

impl Vm {
    pub(crate) fn check_writer_graph(&self, root: &Value) -> Result<()> {
        // Validate before formatting so even an earlier unprintable leaf cannot mask a cycle.
        let mut path = ActivePath::default();
        let mut frames = Vec::new();
        let mut pending = crate::heap::VectorIter::from_slice(core::slice::from_ref(root))
            .cloned()
            .chain(None);
        let mut count = 0;
        let mut scan = crate::gc_work::RootScan::new(Some(&self.cancellation));
        loop {
            scan.visit()?;
            let Some(value) = pending.next() else {
                let Some((id, siblings)) = frames.pop() else {
                    return Ok(());
                };
                path.leave(id);
                pending = siblings;
                continue;
            };
            let Value::Object(id) = value else { continue };
            count += 1;
            if count > self.limits.syntax_nodes {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Writer traversal limit exceeded",
                ));
            }
            let children = match self.heap.get(&Value::Object(id))? {
                Object::Pair(..) | Object::PagedPair => {
                    let (car, cdr, _) = self
                        .heap
                        .pair_fields(&Value::Object(id))
                        .expect("pair fields");
                    crate::heap::VectorIter::from_slice(core::slice::from_ref(car))
                        .cloned()
                        .chain(Some(cdr))
                }
                Object::Vector(values, _) => values.iter().cloned().chain(None),
                _ => continue,
            };
            path.enter(id, None, "Cyclic datum has no external representation")?;
            frames
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Writer work allocation failed"))?;
            frames.push((id, pending));
            pending = children;
        }
    }
}
struct Traversal<'a> {
    work: Vec<Work>,
    active: ActivePath,
    storage: Option<&'a ResourceBudget>,
}
impl Traversal<'_> {
    fn push(&mut self, item: Work) -> Result<()> {
        if self.work.len() == self.work.capacity() {
            let extra = self.work.capacity().max(1);
            if let Some(budget) = self.storage {
                budget.allocate(extra.saturating_mul(core::mem::size_of::<Work>()) as u64)?;
            }
            self.work
                .try_reserve_exact(extra)
                .map_err(|_| Error::allocation_failed("Printer work allocation failed"))?;
        }
        self.work.push(item);
        Ok(())
    }
    fn enter(&mut self, id: usize) -> Result<()> {
        self.active.enter(
            id,
            self.storage,
            "Cyclic datum has no external representation",
        )
    }
}
fn symbol(out: &mut Output<'_>, name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(assertion(
            "Empty symbol has no R6RS external representation",
        ));
    }
    for (i, c) in name.char_indices() {
        if crate::reader::symbol_literal(name, i, c) {
            out.character(c)?;
        } else {
            out.escape(c)?;
        }
    }
    Ok(())
}

pub(super) fn render(
    vm: &Vm,
    value: &Value,
    display: bool,
    budget_numbers: bool,
) -> Result<String> {
    render_with_limit_kind(vm, value, display, budget_numbers, ErrorKind::Assertion)
}

pub(super) fn render_with_limit_kind(
    vm: &Vm,
    value: &Value,
    display: bool,
    budget_numbers: bool,
    limit_error: ErrorKind,
) -> Result<String> {
    // Host result formatting runs after evaluation and has its own output bound.
    let storage = vm
        .heap
        .budget
        .as_ref()
        .filter(|_| budget_numbers && vm.running);
    let mut out = Output {
        vm,
        storage,
        limit_error,
        text: String::new(),
        units: 0,
    };
    let mut traversal = Traversal {
        work: Vec::new(),
        active: ActivePath::default(),
        storage,
    };
    let mut steps = 0usize;
    traversal.push(Work::Item(value.clone(), false))?;
    while let Some(next) = traversal.work.pop() {
        vm.charge_work(1)?;
        // Vector cursors bound workspace without adding artificial JVM printer steps.
        if !matches!(next, Work::Vector(..)) {
            steps += 1;
            if steps > WORK_ITEMS {
                return Err(Error::try_message(
                    limit_error,
                    "Printed value exceeds resource limit",
                ));
            }
        }
        let (value, tail) = match next {
            Work::Text(text) => {
                out.append(text)?;
                continue;
            }
            Work::Leave(id) => {
                traversal.active.leave(id);
                continue;
            }
            Work::Vector(value, index) => {
                let Object::Vector(values, _) = vm.heap.get(&value)? else {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Invalid printer vector cursor",
                    ));
                };
                if index + 1 < values.len() {
                    traversal.push(Work::Vector(value.clone(), index + 1))?;
                }
                traversal.push(Work::Item(values[index].clone(), false))?;
                if index != 0 {
                    traversal.push(Work::Text(" "))?;
                }
                continue;
            }
            Work::Item(value, tail) => (value, tail),
        };
        if tail && value == Value::Nil {
            continue;
        }
        if let Value::Object(id) = &value {
            if let Some((car, cdr, _)) = vm.heap.pair_fields(&value) {
                traversal.enter(*id)?;
                out.append(if tail { " " } else { "(" })?;
                if !tail {
                    traversal.push(Work::Text(")"))?;
                }
                traversal.push(Work::Leave(*id))?;
                traversal.push(Work::Item(cdr.clone(), true))?;
                traversal.push(Work::Item(car.clone(), false))?;
                continue;
            }
        }
        if tail {
            out.append(" . ")?;
        }
        match value {
            Value::Primitive(_) | Value::Host(_) | Value::NativeHost(_) => {
                out.append("#<procedure>")?
            }
            Value::Nil => out.append("()")?,
            Value::Unspecified => out.append("#<unspecified>")?,
            Value::Boolean(b) => out.append(if b { "#t" } else { "#f" })?,
            Value::Character(c) => {
                if display {
                    out.character(c)?;
                } else {
                    out.append("#\\x")?;
                    out.hex_scalar(c)?;
                }
            }
            Value::Symbol(name) => symbol(&mut out, &name)?,
            Value::Object(id) => match vm.heap.get(&Value::Object(id))? {
                Object::Vector(values, _) => {
                    traversal.enter(id)?;
                    out.append("#(")?;
                    traversal.push(Work::Leave(id))?;
                    traversal.push(Work::Text(")"))?;
                    if !values.is_empty() {
                        traversal.push(Work::Vector(Value::Object(id), 0))?;
                    }
                }
                Object::String(chars, _) => {
                    if !display {
                        out.character('"')?;
                    }
                    let uniform = vm.heap.has_uniform_tail(id);
                    for &raw in chars {
                        let c = if uniform { chars[0] } else { raw };
                        if display {
                            out.character(c)?;
                        } else {
                            match c {
                                '"' => out.append("\\\"")?,
                                '\\' => out.append("\\\\")?,
                                '\n' => out.append("\\n")?,
                                '\r' => out.append("\\r")?,
                                '\t' => out.append("\\t")?,
                                c if c.is_control() || c == '\u{2028}' => {
                                    out.escape(c)?;
                                }
                                _ => out.character(c)?,
                            }
                        }
                    }
                    if !display {
                        out.character('"')?;
                    }
                }
                Object::Bytevector(bytes, _) => {
                    out.append("#vu8(")?;
                    let uniform = vm.heap.has_uniform_tail(id);
                    for (i, &raw) in bytes.iter().enumerate() {
                        let byte = if uniform { bytes[0] } else { raw };
                        if i != 0 {
                            out.character(' ')?;
                        }
                        let digits = [b'0' + byte / 100, b'0' + byte / 10 % 10, b'0' + byte % 10];
                        let start = if byte >= 100 {
                            0
                        } else if byte >= 10 {
                            1
                        } else {
                            2
                        };
                        for &digit in &digits[start..] {
                            out.character(char::from(digit))?;
                        }
                    }
                    out.character(')')?;
                }
                Object::Number(n) => {
                    let text = if budget_numbers {
                        n.write_checked(10, None, &mut |work, allocation| {
                            crate::runtime_costs::reserve(vm, work, allocation)
                        })?
                    } else {
                        n.write_checked(10, None, &mut |_, _| Ok(()))?
                    };
                    out.append(&text)?;
                }
                Object::HostReference(reference) => {
                    out.append("#<host:")?;
                    out.append(reference.type_name())?;
                    out.character('>')?;
                }
                Object::Closure { .. }
                | Object::CaseClosure(_)
                | Object::Continuation(_)
                | Object::Native(_) => out.append("#<procedure>")?,
                Object::Hashtable(_) => out.append("#<hashtable>")?,
                Object::EvaluationEnvironment(_)
                | Object::Env { .. }
                | Object::LexicalEnv { .. } => {
                    out.append("#<environment>")?
                }
                Object::Port(_) => out.append("#<port>")?,
                Object::ReaderToken(_) => out.append("#<reader-token>")?,
                Object::Eof => out.append("#<eof>")?,
                Object::Codec(_) => out.append("#<codec>")?,
                Object::Transcoder(_) => out.append("#<transcoder>")?,
                Object::Syntax(_) => out.append("#<syntax>")?,
                Object::SyntaxPlan(_) => out.append("#<syntax-plan>")?,
                Object::VariableTransformer(_) => out.append("#<variable-transformer>")?,
                Object::PortPosition { .. } => out.append("#<custom-port-position>")?,
                Object::Condition(_) => out.append("#<condition>")?,
                Object::Promise { .. } => out.append("#<promise>")?,
                Object::Enumeration { .. } => out.append("#<enum-set>")?,
                Object::RecordType(_) => out.append("#<record-type>")?,
                Object::Record(..) => out.append("#<record>")?,
                Object::ConstructorDescriptor { .. } => {
                    out.append("#<record-constructor-descriptor>")?
                }
                Object::Pair(..) | Object::PagedPair => {
                    unreachable!("pairs handled before leaf rendering")
                }
            },
        }
    }
    Ok(out.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, Datum};
    use alloc::{format, vec};

    fn running_printer(allocation_bytes: u64) -> Vm {
        let mut vm = Vm::default();
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes,
                snapshot_bytes: 0,
                source_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
        vm.running = true;
        vm
    }

    #[test]
    fn host_graph_limits_count_shared_occurrences_and_precede_render_errors() {
        let mut vm = Vm::default();
        let graph = vm
            .eval("(let ((s (string #\\a))) (vector s s))")
            .unwrap()
            .objects
            .remove(0);
        let ring = vm
            .eval(r#"(let ((v (vector (string->symbol "") #f))) (vector-set! v 1 v) v)"#)
            .unwrap()
            .objects
            .remove(0);
        vm.limits.syntax_nodes = 3;
        assert_eq!(vm.write_value(&graph).unwrap(), r#"#("a" "a")"#);
        assert_eq!(
            vm.write_value(&ring).unwrap_err().message,
            "Cyclic datum has no external representation"
        );
        vm.limits.syntax_nodes = 2;
        assert_eq!(
            vm.write_value(&graph).unwrap_err().kind,
            ErrorKind::Resource
        );
        vm.limits.syntax_nodes = 1;
        assert_eq!(
            vm.write_value(&ring).unwrap_err().message,
            "Writer traversal limit exceeded"
        );
    }

    #[test]
    fn host_graph_checks_cancellation_on_a_wide_immediate_vector() {
        let mut vm = Vm::default();
        let value = vm
            .heap
            .alloc(Object::Vector(
                vec![Value::Boolean(true); 8193].into(),
                false,
            ))
            .unwrap();
        vm.cancellation = Cancellation::after_polls(4).0;
        assert_eq!(
            vm.check_writer_graph(&value).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        vm.cancellation = Cancellation::default();
        vm.check_writer_graph(&value).unwrap();
    }

    #[test]
    fn printer_storage_accounts_for_utf8_growth() {
        let vm = running_printer(4096);
        let symbol = Value::Symbol("中文中文中文中文中文中文中文中文".into());
        let text = render(&vm, &symbol, true, true).unwrap();
        assert_eq!(text, "中文中文中文中文中文中文中文中文");
        assert!(vm.resources().allocation_bytes >= text.len() as u64);
    }

    #[test]
    fn printer_storage_is_cumulative_across_calls() {
        let vm = running_printer(1024);
        let value = Value::Symbol("alphabet".into());
        for _ in 0..256 {
            match render(&vm, &value, false, true) {
                Ok(text) => assert_eq!(text, "alphabet"),
                Err(error) => {
                    assert_eq!(error.kind, ErrorKind::Resource);
                    return;
                }
            }
        }
        panic!("repeated output did not consume the allocation budget");
    }

    #[test]
    fn printer_storage_accounts_for_nested_traversal() {
        let mut vm = Vm::default();
        let mut value = Value::Nil;
        for _ in 0..16 {
            value = vm
                .heap
                .alloc(Object::Vector(vec![value].into(), true))
                .unwrap();
        }
        let limits = crate::ResourceLimits {
            allocation_bytes: 128,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        };
        vm.attach_budget(Some(crate::resources::ResourceBudget::new(limits).unwrap()));
        vm.running = true;
        assert_eq!(
            render(&vm, &value, false, true).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert!(render(&vm, &value, false, false).is_ok());
    }

    #[test]
    fn dynamic_nesting_is_independent_of_source_depth_and_host_output_limit() {
        let mut vm = Vm::default();
        vm.limits.syntax_depth = 1;
        vm.limits.output_bytes = 3;
        let mut value = Value::Boolean(true);
        let mut expected = 2;
        for n in 0..20000 {
            value = if n % 2 == 0 {
                expected += 2;
                vm.heap
                    .alloc(Object::Pair(value, Value::Nil, true))
                    .unwrap()
            } else {
                expected += 3;
                vm.heap
                    .alloc(Object::Vector(vec![value].into(), true))
                    .unwrap()
            };
        }
        assert_eq!(render(&vm, &value, false, true).unwrap().len(), expected);
        assert_eq!(render(&vm, &value, true, true).unwrap().len(), expected);
        vm.limits.syntax_depth = 128;
        assert_eq!(
            vm.eval("(display \"abcd\")").unwrap_err().kind,
            ErrorKind::Resource
        );
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn unicode_limit_counts_utf16_and_retains_catchable_size_errors() {
        let mut vm = Vm::default();
        for (character, length, display, allowed) in [
            ('\u{4e2d}', OUTPUT_UNITS, true, true),
            ('a', OUTPUT_UNITS - 2, false, true),
            ('a', OUTPUT_UNITS - 1, false, false),
            ('\u{1f600}', OUTPUT_UNITS / 2 - 1, false, true),
            ('\u{1f600}', OUTPUT_UNITS / 2, false, false),
        ] {
            let value = vm
                .heap
                .alloc(Object::String(vec![character; length], true))
                .unwrap();
            let printed = render(&vm, &value, display, true);
            if allowed {
                let text = printed.unwrap();
                assert_eq!(text.encode_utf16().count(), OUTPUT_UNITS);
                assert_eq!(text.chars().count(), length + if display { 0 } else { 2 });
            } else {
                assert_eq!(printed.unwrap_err().kind, ErrorKind::Assertion);
            }
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn unprintable_values_keep_typed_results_and_failed_prints_leave_ports_unchanged() {
        let mut vm = Vm::default();
        let result = vm.eval("(string->symbol \"\")").unwrap();
        assert_eq!(
            vm.export_value(&result.objects[0]).unwrap(),
            Datum::symbol("")
        );
        assert_eq!(
            result.printed_values().next().unwrap().unwrap_err().kind,
            ErrorKind::Assertion
        );
        for call in [
            "(write (string->symbol \"\") p)",
            "(write (let ((x (list 1))) (set-cdr! x x) x) p)",
            "(put-datum p (let ((x (vector 1))) (vector-set! x 0 x) x))",
        ] {
            let source = format!(
                "(let-values (((p get) (open-string-output-port))) (put-string p \"prefix\") \
                 (guard (e ((assertion-violation? e) (get))) {call} #f))"
            );
            assert_eq!(vm.eval(&source).unwrap().values, ["\"prefix\""]);
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
        let shared = vm.eval("(let ((x (list 1 2))) (vector x x))").unwrap();
        assert_eq!(shared.values, ["#((1 2) (1 2))"]);
    }

    #[test]
    fn port_capacity_failure_preserves_preexisting_text() {
        let mut vm = Vm::default();
        let result = vm
            .eval(
                "(let-values (((p get) (open-string-output-port)))
             (put-string p \"prefix\")
             (guard (e ((implementation-restriction-violation? e) (get)))
               (write (make-string 1048575 #\\a) p) #f))",
            )
            .unwrap();
        assert_eq!(result.values, ["\"prefix\""]);
    }

    #[test]
    fn cancellation_during_large_print_keeps_the_vm_reusable() {
        let mut vm = Vm::default();
        let value = vm
            .heap
            .alloc(Object::String(vec!['a'; 100000], true))
            .unwrap();
        vm.cancellation = Cancellation::after_polls(200).0;
        assert_eq!(
            render(&vm, &value, false, true).unwrap_err().kind,
            ErrorKind::Cancelled
        );
        vm.cancellation = Cancellation::default();
        assert_eq!(render(&vm, &value, false, true).unwrap().len(), 100002);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[cfg(feature = "std")]
    #[test]
    fn deep_printing_uses_a_small_native_stack() {
        let mut vm = Vm::default();
        let mut value = Value::Boolean(false);
        for _ in 0..16384 {
            value = vm
                .heap
                .alloc(Object::Vector(vec![value].into(), true))
                .unwrap();
        }
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(move || {
                assert_eq!(
                    render(&vm, &value, false, true).unwrap().len(),
                    2 + 16384 * 3
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
