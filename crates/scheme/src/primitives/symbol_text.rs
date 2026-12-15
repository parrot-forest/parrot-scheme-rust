use super::Action;
use crate::heap::SymbolName;
use crate::{
    Error, Result, Vm,
    heap::{Object, Value},
    native_work::PendingWork,
};
use alloc::vec::Vec;

pub(crate) struct SymbolSpelling {
    pub(crate) source: Value,
    offset: usize,
    bytes: usize,
    utf16: usize,
    spelling: Option<alloc::string::String>,
}

impl SymbolSpelling {
    pub(super) fn start(vm: &mut Vm, source: Value, length: usize) -> Result<Action> {
        vm.charge_work(length as u64)?;
        let mut work = Self {
            source,
            offset: 0,
            bytes: 0,
            utf16: 0,
            spelling: None,
        };
        if length > SymbolText::BLOCK && vm.is_running() {
            return Ok(Action::Work(PendingWork::SymbolSpelling(work)));
        }
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        vm.charge_work(0)?;
        let chars = super::string(vm, &self.source)?;
        let end = self
            .offset
            .saturating_add(SymbolText::BLOCK)
            .min(chars.len());
        let chunk = &chars[self.offset..end];
        if let Some(name) = &mut self.spelling {
            if self.offset == chars.len() {
                if chars.len() > SymbolText::BLOCK {
                    return Value::encoded_symbol(core::mem::take(name)).map(Some);
                }
                return Value::symbol(name).map(Some);
            }
            name.extend(chunk);
            self.offset = end;
        } else {
            for c in chunk {
                self.bytes += c.len_utf8();
                self.utf16 += c.len_utf16();
            }
            self.offset = end;
            if end == chars.len() {
                vm.reserve_symbol_storage(self.utf16, self.bytes)?;
                let mut name = alloc::string::String::new();
                name.try_reserve_exact(self.bytes)
                    .map_err(|_| Error::allocation_failed("Symbol spelling allocation failed"))?;
                self.spelling = Some(name);
                self.offset = 0;
            }
        }
        Ok(None)
    }
}

pub(crate) struct SymbolText {
    name: SymbolName,
    offset: usize,
    scalars: usize,
    output: Option<Vec<char>>,
}

impl SymbolText {
    const BLOCK: usize = 256;

    pub(super) fn start(vm: &mut Vm, name: SymbolName) -> Result<Action> {
        vm.charge_work(name.len().div_ceil(4) as u64)?;
        let mut work = Self {
            name,
            offset: 0,
            scalars: 0,
            output: None,
        };
        if work.name.len() > Self::BLOCK && vm.is_running() {
            return Ok(Action::Work(PendingWork::SymbolText(work)));
        }
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        vm.charge_work(0)?;
        let mut end = self.offset + (self.name.len() - self.offset).min(Self::BLOCK);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        let chunk = &self.name[self.offset..end];
        self.offset = end;
        if let Some(output) = &mut self.output {
            output.extend(chunk.chars());
            if end == self.name.len() {
                return vm
                    .heap
                    .alloc(Object::String(core::mem::take(output), false))
                    .map(Some);
            }
        } else {
            self.scalars += chunk.chars().count();
            if end == self.name.len() {
                vm.charge_work((self.scalars - self.name.len().div_ceil(4)) as u64)?;
                vm.check_allocation(self.scalars, core::mem::size_of::<char>())?;
                let mut chars = Vec::new();
                chars
                    .try_reserve_exact(self.scalars)
                    .map_err(|_| Error::allocation_failed("Symbol string allocation failed"))?;
                self.output = Some(chars);
                self.offset = 0;
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod spelling_tests {
    use crate::{ErrorKind, RunState, Vm};
    use alloc::format;

    #[test]
    fn symbol_spelling_owns_the_original_encoding_buffer() {
        use crate::heap::{SymbolName, Value};
        let text = "aé界🙂".repeat(1025);
        let ptr = text.as_ptr();
        let expected = Value::symbol(&text).unwrap();
        let actual = Value::encoded_symbol(text).unwrap();
        assert_eq!(actual, expected);
        let Value::Symbol(SymbolName::Encoded(name)) = actual else {
            panic!()
        };
        assert_eq!(ptr, name.as_str().as_ptr());
    }

    #[test]
    fn symbol_spelling_mixed_representations_share_record_uid() {
        let mut vm = Vm::default();
        let spelling = "abc".repeat(257);
        let source = format!(
            r#"
            (define a '{spelling})
            (define input (string-copy "{spelling}"))
            (define b (string->symbol input))
            (define (record uid)
              (make-record-type-descriptor 'foo #f uid #f #f '#()))
            (define first (record a))
            (string-fill! input #\z)
            (list (eq? a b) (eqv? b a) (symbol=? a b) (equal? (list a) (list b))
                  (pair? (memq b (list a))) (eq? first (record b))
                  (eq? b (string->symbol input)))"#
        );
        assert_eq!(vm.eval(&source).unwrap().values, ["(#t #t #t #t #t #t #f)"]);
    }

    #[test]
    fn symbol_spelling_roundtrip_with_gc_between_blocks() {
        for size in [0usize, 1, 255, 256, 257, 513, 4097] {
            let mut vm = Vm::default();
            vm.start(&format!(
                "(string-length (symbol->string (string->symbol (make-string {size} #\\x1f642))))"
            ))
            .unwrap();
            let mut pages = 0;
            let mut finished = false;
            for _ in 0..20000 {
                if vm.debug_event().operation == "CALL string->symbol" {
                    vm.try_collect_garbage().unwrap();
                    pages += 1;
                }
                if let RunState::Complete(out) = vm.run_slice(1).unwrap() {
                    assert_eq!(out.values, [format!("{size}")]);
                    finished = true;
                    break;
                }
            }
            assert!(finished);
            if size > 256 {
                assert!(pages >= 2 * size.div_ceil(256));
            }
        }
    }

    #[test]
    fn symbol_spelling_cancels_scan_and_encoding() {
        for stop in [2, 12] {
            let mut vm = Vm::default();
            vm.eval("(define done #f)").unwrap();
            vm.start("(begin (string->symbol (make-string 2049 #\\a)) (set! done #t))")
                .unwrap();
            let mut ticks = 0;
            for _ in 0..20000 {
                if vm.debug_event().operation == "CALL string->symbol" {
                    ticks += 1;
                    if ticks == stop {
                        break;
                    }
                }
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            }
            assert_eq!(ticks, stop);
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            vm.try_collect_garbage().unwrap();
            assert_eq!(
                vm.eval("(list done (string->symbol \"ok\"))")
                    .unwrap()
                    .values,
                ["(#f ok)"]
            );
        }
    }

    #[test]
    fn symbol_spelling_mixed_unicode_keeps_the_original_spelling() {
        let mut vm = Vm::default();
        let text = "a\u{e9}\u{4e2d}\u{1f642}e\u{301}".repeat(129);
        vm.eval(&format!(
            "(define input (string-copy \"{text}\")) (define saved (string->symbol input))"
        ))
        .unwrap();
        vm.eval("(string-fill! input #\\z)").unwrap();
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval(&format!("(list (string=? (symbol->string saved) \"{text}\") (eq? saved (string->symbol \"{text}\")) (eq? saved (string->symbol input)))")).unwrap().values,["(#t #t #f)"]);
        assert_eq!(
            vm.eval("(string->symbol #f)").unwrap_err().kind,
            ErrorKind::Type
        );
    }
}
