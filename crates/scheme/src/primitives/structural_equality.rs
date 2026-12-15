use super::{Action, eqv, scalar_equality};
#[cfg(test)]
use crate::gc_work::RootScan;
use crate::heap::SymbolName;
use crate::{
    Error, ErrorKind, Result, Vm,
    gc_work::TraceSink,
    heap::{Object, Value},
    native_work::PendingWork,
};
use alloc::vec::Vec;
use hashbrown::HashTable;
#[cfg(test)]
use triomphe::Arc;

type ObjectPair = (usize, usize);

enum Cursor {
    Symbols(SymbolName, SymbolName, usize),
    Sequence(ObjectPair, usize),
}

enum Item {
    Compare(Value, Value),
    Vector(ObjectPair, usize),
}

pub(crate) struct StructuralEquality {
    todo: Vec<Item>,
    class_index: HashTable<usize>,
    classes: Vec<ClassNode>,
    cursor: Option<Cursor>,
    visited: usize,
}

struct ClassNode {
    object: usize,
    parent: usize,
    rank: u8,
}

fn object_hash(object: usize) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in object.to_le_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

fn workspace_failure() -> Error {
    Error::allocation_failed("Equality workspace allocation failed")
}

impl StructuralEquality {
    pub(crate) fn retire_step(&mut self) -> bool {
        self.todo.pop().is_none()
    }

    pub(super) fn new(left: Value, right: Value) -> Result<Self> {
        let mut todo = Vec::new();
        todo.try_reserve(1).map_err(|_| workspace_failure())?;
        todo.push(Item::Compare(left, right));
        Ok(Self {
            todo,
            class_index: HashTable::new(),
            classes: Vec::new(),
            cursor: None,
            visited: 0,
        })
    }

    pub(super) fn start(vm: &Vm, left: Value, right: Value) -> Result<Action> {
        let mut work = Self::new(left, right)?;
        loop {
            if let Some(value) = work.advance(vm)? {
                return Action::return_values([value]);
            }
            if vm.is_running() {
                return Ok(Action::Work(PendingWork::StructuralEquality(work)));
            }
        }
    }

    fn node(&mut self, object: usize) -> &mut ClassNode {
        let index = *self
            .class_index
            .find(object_hash(object), |&i| self.classes[i].object == object)
            .expect("class parent is a rooted member");
        &mut self.classes[index]
    }

    fn root(&mut self, mut object: usize) -> usize {
        loop {
            let parent = self.node(object).parent;
            if parent == object {
                return object;
            }
            let grandparent = self.node(parent).parent;
            self.node(object).parent = grandparent;
            object = grandparent;
        }
    }

    fn join(&mut self, (left, right): ObjectPair, vm: &Vm) -> Result<bool> {
        if left == right {
            return Ok(false);
        }
        let absent = [left, right].map(|id| {
            self.class_index
                .find(object_hash(id), |&i| self.classes[i].object == id)
                .is_none()
        });
        let needed = usize::from(absent[0]) + usize::from(absent[1]);
        if let Some(budget) = &vm.heap.budget {
            budget.allocate(64 * needed as u64)?;
        }
        if needed > self.class_index.capacity() - self.class_index.len() {
            vm.cancellation.check()?;
            self.classes
                .try_reserve(needed)
                .map_err(|_| workspace_failure())?;
            self.class_index
                .try_reserve(needed, |&i| object_hash(self.classes[i].object))
                .map_err(|_| workspace_failure())?;
            vm.cancellation.check()?;
        } else {
            self.classes
                .try_reserve(needed)
                .map_err(|_| workspace_failure())?;
        }
        // Both stores are reserved before publishing any member or union edge.
        for (id, missing) in [left, right].into_iter().zip(absent) {
            if missing {
                let index = self.classes.len();
                self.classes.push(ClassNode {
                    object: id,
                    parent: id,
                    rank: 0,
                });
                self.class_index
                    .insert_unique(object_hash(id), index, |&i| {
                        object_hash(self.classes[i].object)
                    });
            }
        }
        let (x, y) = (self.root(left), self.root(right));
        if x == y {
            return Ok(false);
        }
        let (rx, ry) = (self.node(x).rank, self.node(y).rank);
        if rx < ry {
            self.node(x).parent = y;
        } else {
            self.node(y).parent = x;
            if rx == ry {
                self.node(x).rank += 1;
            }
        }
        Ok(true)
    }

    #[cfg(test)]
    pub(super) fn direct(vm: &Vm, left: &Value, right: &Value) -> Result<bool> {
        let mut work = Self::new(left.clone(), right.clone())?;
        loop {
            if let Some(Value::Boolean(answer)) = work.advance(vm)? {
                return Ok(answer);
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Value>> {
        let mut remaining = 64;
        self.advance_with_budget(vm, &mut remaining)
    }

    pub(super) fn advance_with_budget(
        &mut self,
        vm: &Vm,
        remaining: &mut usize,
    ) -> Result<Option<Value>> {
        while *remaining > 0 {
            *remaining -= 1;
            if let Some(cursor) = &mut self.cursor {
                let result = match cursor {
                    Cursor::Symbols(left, right, offset) => {
                        scalar_equality::symbol_step(vm, left, right, offset)?
                    }
                    Cursor::Sequence((left, right), index) => {
                        let a = vm.heap.get(&Value::Object(*left))?;
                        let b = vm.heap.get(&Value::Object(*right))?;
                        vm.charge_work(1)?;
                        let (same, len) = match (a, b) {
                            (Object::String(a, _), Object::String(b, _)) => {
                                (a[*index] == b[*index], a.len())
                            }
                            (Object::Bytevector(a, _), Object::Bytevector(b, _)) => {
                                (a[*index] == b[*index], a.len())
                            }
                            (Object::Vector(a, _), Object::Vector(_, _)) => {
                                // Charge the same logical pushes before comparing in reverse.
                                // One cursor represents all siblings without cloning them.
                                if let Some(budget) = &vm.heap.budget {
                                    budget.allocate(32)?;
                                }
                                if *index + 1 == a.len() {
                                    self.todo.try_reserve(1).map_err(|_| workspace_failure())?;
                                    self.todo.push(Item::Vector((*left, *right), *index));
                                }
                                (true, a.len())
                            }
                            _ => unreachable!("rooted sequence type changed"),
                        };
                        *index += 1;
                        (!same || *index == len).then_some(same)
                    }
                };
                match result {
                    Some(false) => return Ok(Some(Value::Boolean(false))),
                    Some(true) => self.cursor = None,
                    None => (),
                }
                continue;
            }
            let (a, b) = match self.todo.pop() {
                None => return Ok(Some(Value::Boolean(true))),
                Some(Item::Compare(a, b)) => (a, b),
                Some(Item::Vector((left, right), index)) => {
                    let (Object::Vector(a, _), Object::Vector(b, _)) = (
                        vm.heap.get(&Value::Object(left))?,
                        vm.heap.get(&Value::Object(right))?,
                    ) else {
                        unreachable!("rooted vector changed type")
                    };
                    // Reuse the popped slot. Only one pending sibling per nested
                    // vector is needed, including during an intervening GC.
                    if index > 0 {
                        self.todo.push(Item::Vector((left, right), index - 1));
                    }
                    (a[index].clone(), b[index].clone())
                }
            };
            vm.charge_work(1)?;
            if let Some(budget) = &vm.heap.budget {
                budget.allocate(64)?;
            }
            self.visited = self.visited.saturating_add(1);
            if self.visited > vm.limits.stack_values {
                return Err(Error::try_message(
                    ErrorKind::Resource,
                    "Equality traversal limit exceeded",
                ));
            }
            if let (Value::Symbol(left), Value::Symbol(right)) = (&a, &b) {
                self.cursor = Some(Cursor::Symbols(left.clone(), right.clone(), 0));
                continue;
            }
            if eqv(vm, &a, &b)? {
                continue;
            }
            let (Value::Object(left), Value::Object(right)) = (&a, &b) else {
                return Ok(Some(Value::Boolean(false)));
            };
            let key = (*left, *right);
            let objects = (vm.heap.get(&a)?, vm.heap.get(&b)?);
            let pairs = objects.0.is_pair() && objects.1.is_pair();
            if !pairs && core::mem::discriminant(objects.0) != core::mem::discriminant(objects.1) {
                return Ok(Some(Value::Boolean(false)));
            }
            if !self.join(key, vm)? {
                continue;
            }
            let (alen, blen) = match objects {
                _ if pairs => {
                    let (car, cdr, _) = vm.heap.pair_fields(&a).expect("left pair");
                    let (other_car, other_cdr, _) = vm.heap.pair_fields(&b).expect("right pair");
                    self.todo.try_reserve(2).map_err(|_| workspace_failure())?;
                    self.todo.push(Item::Compare(cdr, other_cdr));
                    self.todo
                        .push(Item::Compare(car.clone(), other_car.clone()));
                    continue;
                }
                (Object::String(a, _), Object::String(b, _)) => (a.len(), b.len()),
                (Object::Bytevector(a, _), Object::Bytevector(b, _)) => (a.len(), b.len()),
                (Object::Vector(a, _), Object::Vector(b, _)) => (a.len(), b.len()),
                _ => return Ok(Some(Value::Boolean(false))),
            };
            if alen != blen {
                return Ok(Some(Value::Boolean(false)));
            }
            if alen != 0 {
                self.cursor = Some(Cursor::Sequence(key, 0));
            }
        }
        Ok(None)
    }

    pub(crate) fn root_page<T: TraceSink<Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        page.indexed(self.classes.len(), |i| {
            Some(Value::Object(self.classes[i].object))
        });
        // Empty Vector work items still consume positions; sparse work is bounded.
        page.indexed(self.todo.len() * 2, |i| match &self.todo[i / 2] {
            Item::Compare(a, b) => Some(if i % 2 == 0 { a.clone() } else { b.clone() }),
            Item::Vector(_, _) => None,
        });
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        out: &mut impl TraceSink<Value>,
        scan: &mut RootScan<'_>,
    ) -> Result<()> {
        // Equivalence classes contain heap indices, which must survive a collection.
        for node in &self.classes {
            scan.visit()?;
            out.push(Value::Object(node.object));
        }
        for item in &self.todo {
            scan.visit()?;
            if let Item::Compare(a, b) = item {
                out.push(a.clone());
                out.push(b.clone());
            }
            // The vector cursor refers to the two objects retained in classes.
        }
        Ok(())
    }
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    use crate::{Cancellation, RunState};

    #[test]
    fn cancelled_growth_keeps_prior_keys_and_does_not_publish_new_pair() {
        for checkpoint in [1, 2] {
            let mut vm = Vm::default();
            let mut work = StructuralEquality::new(Value::Nil, Value::Nil).unwrap();
            let mut keys = Vec::new();
            while work.class_index.capacity() < 1024
                || work.class_index.capacity() - work.classes.len() >= 2
            {
                let key = (keys.len(), usize::MAX - keys.len());
                assert!(work.join(key, &vm).unwrap());
                keys.push(key);
            }
            let capacity = work.class_index.capacity();
            let key = (keys.len(), usize::MAX - keys.len());
            vm.cancellation = Cancellation::after_polls(checkpoint).0;
            assert_eq!(work.join(key, &vm).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(work.classes.len(), keys.len() * 2);
            assert_eq!(work.class_index.capacity() > capacity, checkpoint == 2);
            vm.cancellation = Cancellation::default();
            for old in keys {
                assert!(!work.join(old, &vm).unwrap());
            }
            assert!(work.join(key, &vm).unwrap());
            assert!(!work.join(key, &vm).unwrap());
        }
    }

    #[test]
    fn cycle_growth_slice_can_cancel_collect_and_retry_on_the_same_vm() {
        for after in [false, true] {
            let mut vm = Vm::default();
            vm.eval(
                "(import (rnrs) (rnrs mutable-pairs))
                (define (ring n)
                  (let ((head (cons #t '())))
                    (let loop ((i 1) (p head))
                      (if (= i n) (begin (set-cdr! p head) head)
                          (let ((q (cons #t '()))) (set-cdr! p q) (loop (+ i 1) q))))))
                (define a (ring 4096)) (define b (ring 4096)) (define answer 'old)",
            )
            .unwrap();
            vm.start("(set! answer (equal? a b))").unwrap();
            let mut previous = None;
            loop {
                assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
                if let Some(PendingWork::StructuralEquality(work)) = &vm.native_work {
                    let capacity = work.class_index.capacity();
                    if after {
                        if previous.is_some_and(|old| old >= 1024 && capacity > old) {
                            break;
                        }
                    } else if capacity >= 1024 && capacity - work.classes.len() < 128 {
                        break;
                    }
                    previous = Some(capacity);
                }
            }
            vm.try_collect_garbage().unwrap();
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert!(vm.native_work.is_none());
            vm.try_collect_garbage().unwrap();
            assert_eq!(
                vm.eval("(list answer (equal? a b))").unwrap().values,
                ["(old #t)"]
            );
            assert_eq!(
                vm.eval("(set-car! b #f) (equal? a b)").unwrap().values,
                ["#f"]
            );
        }
    }
}

#[cfg(test)]
mod native_retirement_tests {
    use super::*;
    #[test]
    fn equality_pending_pairs_release_two_references_per_retirement_step() {
        let symbol = Arc::<str>::from("equality-retirement");
        let value = || Value::Symbol(symbol.clone().into());
        let mut work = StructuralEquality::new(value(), value()).unwrap();
        for _ in 0..4095 {
            work.todo.push(Item::Compare(value(), value()));
        }
        let mut work = PendingWork::StructuralEquality(work);
        assert_eq!(Arc::strong_count(&symbol), 8193);
        for _ in 0..64 {
            let before = Arc::strong_count(&symbol);
            assert!(!work.retire_slice(64));
            assert_eq!(before - Arc::strong_count(&symbol), 128);
        }
        assert!(work.retire_slice(1));
        drop(work);
        assert_eq!(Arc::strong_count(&symbol), 1);
    }
}
