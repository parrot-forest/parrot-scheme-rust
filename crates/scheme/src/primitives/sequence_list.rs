use super::{Action, Value, Vm, bytevector, string, vector};
use crate::{Number, Result, gc_work::TraceSink, heap::Object, native_work::PendingWork};

const CHUNK: usize = 64;
const CONDITION_CHUNK: usize = 256;

pub(crate) enum Source {
    Vector,
    Condition,
    String,
    Bytevector,
    IntegerFields {
        width: usize,
        little: bool,
        signed: bool,
    },
}

pub(crate) struct SequenceList {
    kind: Source,
    source: Value,
    remaining: usize,
    paged: bool,
    tail: Value,
}

impl SequenceList {
    pub(crate) fn start(vm: &mut Vm, kind: Source, source: Value) -> Result<Action> {
        let remaining = match kind {
            Source::Vector => vector(vm, &source)?.len(),
            Source::Condition => crate::conditions::components(vm, &source)?.len(),
            Source::String => string(vm, &source)?.len(),
            Source::Bytevector => bytevector(vm, &source)?.len(),
            Source::IntegerFields { width, .. } => {
                let len = bytevector(vm, &source)?.len();
                if len % width != 0 {
                    return Err(crate::Error::try_message(
                        crate::ErrorKind::Assertion,
                        "Incomplete integer field",
                    ));
                }
                len / width
            }
        };
        let mut work = Self {
            kind,
            source,
            remaining,
            paged: remaining >= 256,
            tail: Value::Nil,
        };
        if remaining > work.chunk() && vm.is_running() {
            return Ok(Action::Work(PendingWork::SequenceList(work)));
        }
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match self.kind {
            Source::Vector => "vector->list",
            Source::Condition => "simple-conditions",
            Source::String => "string->list",
            Source::Bytevector => "bytevector->u8-list",
            Source::IntegerFields { signed: true, .. } => "bytevector->sint-list",
            Source::IntegerFields { signed: false, .. } => "bytevector->uint-list",
        }
    }

    fn chunk(&self) -> usize {
        match self.kind {
            Source::IntegerFields { width, .. } => (256 / width).clamp(1, CHUNK),
            Source::Condition => CONDITION_CHUNK,
            _ => CHUNK,
        }
    }

    pub(crate) fn roots(&self, sink: &mut impl TraceSink<Value>) {
        sink.push(self.source.clone());
        sink.push(self.tail.clone());
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        let stop = self.remaining.saturating_sub(self.chunk());
        while self.remaining > stop {
            vm.charge_work(1)?;
            let i = self.remaining - 1;
            let item = match self.kind {
                Source::Vector => vector(vm, &self.source)?[i].clone(),
                Source::Condition => crate::conditions::components(vm, &self.source)?[i].clone(),
                Source::String => Value::Character(string(vm, &self.source)?[i]),
                Source::Bytevector => {
                    let byte = bytevector(vm, &self.source)?[i];
                    vm.num(Number::integer(byte.into()))?
                }
                Source::IntegerFields {
                    width,
                    little,
                    signed,
                } => {
                    vm.charge_work((width - 1) as u64)?;
                    let bytes = bytevector(vm, &self.source)?;
                    let field = crate::bytevectors::integer(
                        bytes,
                        i * width,
                        width,
                        little,
                        signed,
                        (vm.limits.exact_bits() / 8) as usize,
                    )?;
                    vm.num(Number::Exact(num_rational::BigRational::from_integer(
                        field,
                    )))?
                }
            };
            // simple-conditions returns an immutable spine, including across slice boundaries.
            let mutable = !matches!(self.kind, Source::Condition);
            self.tail = if self.paged && mutable {
                vm.heap.sequence_pair(item, self.tail.clone())?
            } else {
                vm.heap
                    .alloc(Object::Pair(item, self.tail.clone(), mutable))?
            };
            self.remaining = i;
        }
        Ok((self.remaining == 0).then(|| self.tail.clone()))
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;
    use crate::ErrorKind;
    use alloc::vec;

    #[test]
    fn fixed_objects_sequence_pair_refusal_keeps_tail_across_page_and_slot_boundaries() {
        for (length, published) in [(65, 0), (255, 64), (256, 255), (513, 256), (513, 512)] {
            let mut vm = Vm::default();
            let input = vm
                .heap
                .alloc(Object::Vector(
                    vec![Value::Character('x'); length].into(),
                    true,
                ))
                .unwrap();
            vm.start("42").unwrap();
            let Action::Work(PendingWork::SequenceList(mut work)) =
                SequenceList::start(&mut vm, Source::Vector, input.clone()).unwrap()
            else {
                panic!("long vector conversion must yield");
            };
            let limit = vm.heap.set_test_object_limit(vm.heap.live + published);
            let before = vm.heap.live;
            loop {
                match work.advance(&mut vm) {
                    Ok(None) => continue,
                    Err(err) => {
                        assert_eq!(err.kind, ErrorKind::Resource);
                        break;
                    }
                    Ok(Some(_)) => panic!("conversion succeeded with too few slots"),
                }
            }
            assert_eq!(vm.heap.live, before + published);
            assert_eq!(work.remaining, length - published);
            let mut roots = vec![];
            work.roots(&mut roots);
            assert_eq!(roots, [input.clone(), work.tail.clone()]);
            // Trace the partial spine and the immutable input across the failed publication.
            vm.native_work = Some(PendingWork::SequenceList(work));
            vm.try_collect_garbage().unwrap();
            let Some(PendingWork::SequenceList(retained)) = vm.native_work.take() else {
                panic!("collection discarded the pending conversion");
            };
            work = retained;
            vm.heap.set_test_object_limit(limit);
            let result = loop {
                if let Some(value) = work.advance(&mut vm).unwrap() {
                    break value;
                }
            };
            let mut cursor = result;
            for _ in 0..length {
                assert_eq!(
                    matches!(vm.heap.get(&cursor).unwrap(), Object::PagedPair),
                    length >= 256
                );
                let (car, cdr, mutable) = vm.heap.pair_fields(&cursor).unwrap();
                assert!(mutable);
                assert_eq!(*car, Value::Character('x'));
                cursor = cdr;
            }
            assert_eq!(cursor, Value::Nil);
        }
    }
}
