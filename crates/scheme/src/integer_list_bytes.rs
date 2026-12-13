use super::{check_integer, error, little, put_integer, size};
use crate::{
    Error, ErrorKind, Result, Vm,
    gc_work::TraceSink,
    heap::{Object, Value},
    native_work::PendingWork,
    primitives::Action,
    vm::list_spine::{CHUNK, ListSpine},
};
use alloc::vec::Vec;

pub(crate) struct IntegerListBytes {
    spine: ListSpine,
    endian_arg: Value,
    width_arg: Value,
    signed: bool,
    format: Option<(bool, usize)>,
    cursor: Value,
    bytes: Vec<u8>,
}

impl IntegerListBytes {
    pub(super) fn start(vm: &mut Vm, args: &[Value], signed: bool) -> Result<Action> {
        let mut work = Self {
            spine: ListSpine::new(args[0].clone()),
            endian_arg: args[1].clone(),
            width_arg: args[2].clone(),
            signed,
            format: None,
            cursor: Value::Nil,
            bytes: Vec::new(),
        };
        loop {
            if let Some(result) = work.advance(vm)? {
                return Action::return_values([result]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::IntegerListBytes(work)));
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        if self.signed {
            "sint-list->bytevector"
        } else {
            "uint-list->bytevector"
        }
    }

    pub(crate) fn roots(&self, roots: &mut impl TraceSink<Value>) {
        self.spine.roots(roots);
        roots.push(self.endian_arg.clone());
        roots.push(self.width_arg.clone());
        roots.push(self.cursor.clone());
    }

    pub(crate) fn restart(&mut self) {
        self.spine.restart_after_cdr_write();
        self.format = None;
        self.cursor = Value::Nil;
        self.bytes = Vec::new();
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let (little_endian, width) = if let Some(format) = self.format {
            format
        } else {
            // The JVM validates the entire list before the endianness, width, or elements.
            if !self.spine.visit_chunk(vm, |_| Ok(()))? {
                return Ok(None);
            }
            let endian = little(&self.endian_arg)?;
            let width = size(vm, &self.width_arg)?;
            let length = self
                .spine
                .length()
                .checked_mul(width)
                .filter(|n| *n <= 1_048_576)
                .ok_or_else(|| error(ErrorKind::Restriction, "Bytevector size limit exceeded"))?;
            if length > vm.limits.heap_bytes {
                return Err(error(ErrorKind::Resource, "Bytevector size limit exceeded"));
            }
            vm.check_allocation(length, 1)?;
            vm.charge_work(length as u64)?;
            self.bytes
                .try_reserve_exact(length)
                .map_err(|_| Error::allocation_failed("Bytevector allocation failed"))?;
            self.format = Some((endian, width));
            self.cursor = self.spine.head().clone();
            (endian, width)
        };
        // As in the reverse conversion, a wide field occupies a slice on its own.
        for _ in 0..(256 / width).clamp(1, CHUNK) {
            if self.cursor == Value::Nil {
                break;
            }
            vm.charge_work(0)?;
            let Some((value, next, _)) = vm.heap.pair_fields(&self.cursor) else {
                return Err(error(ErrorKind::Type, "Expected proper list"));
            };
            let integer = vm.number_ref(value)?.integer_ref()?;
            check_integer(integer, width, self.signed)?;
            let start = self.bytes.len();
            self.bytes.resize(start + width, 0);
            put_integer(&mut self.bytes[start..], little_endian, integer);
            self.cursor = next;
        }
        if self.cursor != Value::Nil {
            return Ok(None);
        }
        let bytes = core::mem::take(&mut self.bytes);
        Ok(Some(vm.heap.alloc(Object::Bytevector(bytes, true))?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunState;

    const SETUP: &str = "(define xs (let loop ((n 129) (xs '())) \
        (if (= n 0) xs (loop (- n 1) (cons n xs))))) (define result 'old) xs";

    fn reach(vm: &mut Vm, encoding: bool) {
        for _ in 0..256 {
            if matches!(&vm.native_work, Some(PendingWork::IntegerListBytes(work))
                if work.format.is_some() == encoding)
            {
                return;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("integer list conversion did not yield in the requested phase");
    }

    #[test]
    fn cancellation_in_either_pass_preserves_result_and_allows_retry() {
        for encoding in [false, true] {
            let mut vm = Vm::default();
            vm.eval(SETUP).unwrap();
            let program = "(set! result (uint-list->bytevector xs 'big 4))";
            vm.start(program).unwrap();
            reach(&mut vm, encoding);
            vm.try_collect_garbage().unwrap();
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(vm.eval("result").unwrap().values, ["old"]);
            vm.eval(program).unwrap();
            assert_eq!(
                vm.eval("(bytevector-uint-ref result 512 'big 4)")
                    .unwrap()
                    .values,
                ["129"]
            );
        }
    }

    #[test]
    fn rewiring_while_encoding_discards_partial_bytes_and_rechecks_shape() {
        let mut vm = Vm::default();
        let head = vm.eval(SETUP).unwrap().objects.remove(0);
        let minus = vm.eval("-256").unwrap().objects.remove(0);
        let nil = vm.eval("'()").unwrap().objects.remove(0);
        let program = "(set! result (sint-list->bytevector xs 'little 4))";
        vm.start(program).unwrap();
        reach(&mut vm, true);
        vm.set_pair_cdr(&head, &head).unwrap();
        vm.try_collect_garbage().unwrap();
        loop {
            match vm.run_slice(1) {
                Ok(RunState::Yielded) => continue,
                Err(e) => {
                    assert_eq!(e.kind, ErrorKind::Type);
                    break;
                }
                _ => panic!("rewired cycle accepted"),
            }
        }
        assert_eq!(vm.eval("result").unwrap().values, ["old"]);
        vm.set_pair_cdr(&head, &nil).unwrap();
        vm.set_pair_car(&head, &minus).unwrap();
        vm.eval(program).unwrap();
        assert_eq!(
            vm.eval("(bytevector->u8-list result)").unwrap().values,
            ["(0 255 255 255)"]
        );
    }

    #[test]
    fn car_write_after_first_encoded_block_is_visible_after_gc() {
        let mut vm = Vm::default();
        let head = vm.eval(SETUP).unwrap().objects.remove(0);
        let replacement = vm.eval("65535").unwrap().objects.remove(0);
        vm.start("(set! result (uint-list->bytevector xs 'big 2))")
            .unwrap();
        reach(&mut vm, true);
        vm.set_pair_car(&head, &replacement).unwrap();
        vm.try_collect_garbage().unwrap();
        while matches!(vm.run_slice(1).unwrap(), RunState::Yielded) {}
        let read =
            "(list (bytevector-uint-ref result 0 'big 2) (bytevector-uint-ref result 256 'big 2))";
        assert_eq!(vm.eval(read).unwrap().values, ["(65535 129)"]);
    }

    #[test]
    fn validates_shape_then_endianness_then_width_before_elements() {
        let mut vm = Vm::default();
        for (source, kind) in [
            (
                "(uint-list->bytevector '(bad . tail) 'unknown 0)",
                ErrorKind::Type,
            ),
            (
                "(uint-list->bytevector '(bad) 'unknown 8193)",
                ErrorKind::Assertion,
            ),
            ("(uint-list->bytevector '(bad) 'big 8193)", ErrorKind::Type),
            ("(uint-list->bytevector '(bad) 'big 2)", ErrorKind::Type),
            (
                "(uint-list->bytevector '(-1) 'little 2)",
                ErrorKind::Assertion,
            ),
        ] {
            assert_eq!(vm.eval(source).unwrap_err().kind, kind, "{source}");
        }
        let wide = "(let ((a (sint-list->bytevector '(-2 1) 'big 8192))) \
                    (list (bytevector-length a) (bytevector-u8-ref a 0) \
                          (bytevector-u8-ref a 8191) (bytevector-u8-ref a 16383)))";
        assert_eq!(vm.eval(wide).unwrap().values, ["(16384 255 254 1)"]);
    }
}
