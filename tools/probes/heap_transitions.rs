use super::{Heap, Object, Value};
use crate::{ErrorKind, LibrarySet, Limits, Vm, ports::Port};
use alloc::{string::String, vec, vec::Vec};

#[test]
fn environment_preflight() {
    let mut heap = Heap::new(4, 1 << 20);
    let names = (0..129)
        .map(|n| alloc::format!("name{n}"))
        .collect::<Vec<String>>();
    let limit = heap.set_test_object_limit(0);
    for count in [0, 63, 64, 65, 129] {
        let result = heap.check_environment(names.iter().take(count), |_| Ok(()));
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!((heap.live, heap.bytes), (0, 0));
    }
    heap.set_test_object_limit(limit);
    heap.check_environment(names.iter(), |_| Ok(())).unwrap();
    assert_eq!((heap.live, heap.bytes), (0, 0));
}

#[test]
fn reduced_environment() {
    let build = || Vm::with_libraries(Limits::default(), LibrarySet::only(&[]).unwrap());
    let mut control = build().unwrap();
    assert_eq!(control.eval("(+ 20 22)").unwrap().values, ["42"]);
    refuse_next("Env");
    assert!(matches!(build(), Err(e) if e.kind == ErrorKind::Resource));
    check_refused();
    control.try_collect_garbage().unwrap();
    assert_eq!(control.eval("(+ 40 2)").unwrap().values, ["42"]);
    assert_eq!(build().unwrap().eval("(+ 41 1)").unwrap().values, ["42"]);
}

#[test]
fn retained_object_sentinel() {
    let mut heap = Heap::new(0, 1 << 20);
    let mut payload = Object::String(vec!['x'; 4096], true);
    let Object::String(chars, _) = &payload else {
        unreachable!()
    };
    let address = chars.as_ptr();
    assert_eq!(
        heap.alloc_retained(&mut payload).unwrap_err().kind,
        ErrorKind::Resource
    );
    assert!(matches!(&payload, Object::String(chars, true) if chars.as_ptr() == address));
    assert_eq!((heap.live, heap.bytes), (0, 0));
    heap.set_test_object_limit(1);
    let handle = heap.alloc_retained(&mut payload).unwrap();
    assert!(matches!(payload, Object::Eof));
    heap.collect(vec![handle.clone()]);
    assert!(
        matches!(heap.get(&handle), Ok(Object::String(chars, true)) if chars.as_ptr() == address)
    );
    heap.collect(Vec::new());
    assert_eq!((heap.live, heap.bytes), (0, 0));
}

#[test]
fn paged_identity() {
    let mut heap = Heap::new(2048, 4 << 20);
    let mut tail = Value::Nil;
    let mut middle = Value::Nil;
    for n in 0..700 {
        tail = heap.sequence_pair(Value::Boolean(true), tail).unwrap();
        if n == 256 {
            middle = tail.clone();
        }
    }
    assert!(matches!(heap.get_optional(&tail), Some(Object::PagedPair)));
    heap.collect(vec![middle.clone()]);
    assert!(heap.get_optional(&tail).is_none());
    assert!(matches!(
        heap.get_optional(&middle),
        Some(Object::PagedPair)
    ));
    heap.collect(Vec::new());
    assert!(heap.get_optional(&middle).is_none());
    assert_eq!((heap.live, heap.bytes), (0, 0));
}

fn port_state(heap: &Heap, handle: &Value) -> (u64, usize, usize) {
    let Object::Port(p) = heap.get(handle).unwrap() else {
        unreachable!()
    };
    (p.revision, p.position, p.data.len())
}

#[test]
fn atomic_port_update() {
    let mut heap = Heap::new(8, 1 << 20);
    let new = |text, len| Port::new(vec![65; len], text, true, false);
    let raw = heap.alloc(Object::Port(new(false, 1))).unwrap();
    let decoded = heap.alloc(Object::Port(new(true, 1))).unwrap();
    let before = heap.bytes;
    let limit = heap.max_bytes;
    heap.max_bytes = before + 16;
    let update = |heap: &mut Heap| {
        heap.replace_input_ports((&raw, new(false, 2)), (&decoded, new(true, 256)))
    };
    assert_eq!(update(&mut heap).unwrap_err().kind, ErrorKind::Resource);
    for id in [&raw, &decoded] {
        assert_eq!(port_state(&heap, id), (0, 0, 1));
    }
    assert_eq!(heap.bytes, before);
    heap.max_bytes = limit;
    heap.collect(vec![raw.clone(), decoded.clone()]);
    update(&mut heap).unwrap();
    assert_eq!(port_state(&heap, &raw), (1, 0, 2));
    assert_eq!(port_state(&heap, &decoded), (1, 0, 256));
}

#[test]
fn single_port_update() {
    let mut vm = Vm::default();
    let port = || Port::new(vec![65, 66], true, true, false);
    let id = vm.heap.alloc(Object::Port(port())).unwrap();
    let root = vm.roots.keep(id.clone()).unwrap();
    let mut next = port();
    next.position = 1;
    let before = vm.heap.bytes;
    refuse_next("Port");
    let error = crate::ports::store(&mut vm, &id, next.clone()).unwrap_err();
    check_refused();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(vm.heap.bytes, before);
    vm.try_collect_garbage().unwrap();
    assert_eq!(port_state(&vm.heap, &id), (0, 0, 2));
    crate::ports::store(&mut vm, &id, next).unwrap();
    assert_eq!(port_state(&vm.heap, &id), (1, 1, 2));
    drop(root);
}

#[test]
fn pair_and_promise_update() {
    for (kind, program, before, expected) in [
        (
            "Pair",
            "(set-car! x 42)",
            "(equal? x '(1 . 2))",
            "(equal? x '(42 . 2))",
        ),
        (
            "Pair",
            "(set-cdr! x 42)",
            "(equal? x '(1 . 2))",
            "(equal? x '(1 . 42))",
        ),
        (
            "Promise",
            "(force p)",
            "(= calls 1)",
            "(and (= (force p) 42) (= calls 2))",
        ),
    ] {
        let mut vm = Vm::default();
        vm.eval("(define x (cons 1 2)) (define calls 0) (define p (delay (begin (set! calls (+ calls 1)) 42)))").unwrap();
        vm.start(program).unwrap();
        refuse_next(kind);
        let error = loop {
            match vm.run_slice(128) {
                Ok(crate::RunState::Yielded) => continue,
                Err(error) => break error,
                _ => panic!("expected a refusal"),
            }
        };
        check_refused();
        assert_eq!(error.kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval(before).unwrap().values, ["#t"]);
        vm.eval(program).unwrap();
        assert_eq!(vm.eval(expected).unwrap().values, ["#t"]);
    }
}

#[test]
fn host_pair_update() {
    let mut vm = Vm::default();
    let value = vm
        .heap
        .alloc(Object::Pair(
            Value::Boolean(true),
            Value::Boolean(true),
            true,
        ))
        .unwrap();
    let pair = vm.roots.keep(value).unwrap();
    let replacement = vm.roots.keep(Value::Boolean(false)).unwrap();
    for car in [true, false] {
        let update = |vm: &mut Vm| {
            if car {
                vm.set_pair_car(&pair, &replacement)
            } else {
                vm.set_pair_cdr(&pair, &replacement)
            }
        };
        let before = vm.write_value(&pair).unwrap();
        refuse_next("Pair");
        assert_eq!(update(&mut vm).unwrap_err().kind, ErrorKind::Resource);
        check_refused();
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.write_value(&pair).unwrap(), before);
        update(&mut vm).unwrap();
        let field = if car {
            vm.pair_car(&pair)
        } else {
            vm.pair_cdr(&pair)
        }
        .unwrap();
        assert!(vm.value_eqv(&field, &replacement).unwrap());
    }
}

extern crate std;
std::thread_local! {
    static DENY: core::cell::Cell<Option<&'static str>> = const { core::cell::Cell::new(None) };
}

fn refuse_next(name: &'static str) {
    assert!(DENY.replace(Some(name)).is_none());
}

fn check_refused() {
    assert_eq!(DENY.take(), Some("denied"));
}

pub(super) fn refuse(object: &Object) -> bool {
    let name = match object {
        Object::Pair(..) => "Pair",
        Object::Port(_) => "Port",
        Object::Promise { .. } => "Promise",
        Object::Env { .. } => "Env",
        _ => return false,
    };
    if DENY.get() != Some(name) {
        return false;
    }
    DENY.set(Some("denied"));
    true
}
