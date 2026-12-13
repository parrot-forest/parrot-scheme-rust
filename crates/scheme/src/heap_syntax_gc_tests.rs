use super::*;
use crate::{
    compiler::{Datum, Function, Op},
    syntax::{Context, Pattern, Plan, Template, Wrapped},
};
use alloc::{boxed::Box, vec};

fn wrapped(datum: Datum) -> Wrapped {
    Wrapped {
        datum: datum.into(),
        context: triomphe::Arc::new(Context::default()),
    }
}

#[test]
fn wrapped_syntax_retains_values_inside_a_nested_plan() {
    let mut heap = Heap::new(16, 1_000_000);
    let keep = heap
        .alloc(Object::Pair(Value::Nil, Value::Nil, true))
        .unwrap();
    let discard = heap
        .alloc(Object::Pair(Value::Nil, Value::Nil, true))
        .unwrap();
    let plan = Plan::Template(Template::Constant(Box::new(wrapped(Datum::Embedded(
        keep.clone(),
    )))));
    let root = heap
        .alloc(Object::Syntax(triomphe::Arc::new(wrapped(
            Datum::SyntaxPlan(plan.into()),
        ))))
        .unwrap();
    heap.collect(vec![root]);
    assert!(
        heap.get(&keep).is_ok(),
        "nested syntax plan lost its embedded root"
    );
    assert!(heap.get(&discard).is_err());
    heap.collect(vec![]);
    assert_eq!(heap.live, 0);
}

#[test]
fn code_plan_scan_observes_cancellation_before_sweeping() {
    for plan in [
        Plan::Pattern {
            pattern: Pattern::Vector(vec![(Pattern::Any, false); 8192]),
            variables: vec![],
        },
        Plan::Template(Template::Vector(
            vec![
                (
                    Template::Variable {
                        index: 0,
                        axes: 0..0
                    },
                    0
                );
                8192
            ],
            None,
        )),
    ] {
        let mut heap = Heap::new(16, 1_000_000);
        let old = heap
            .alloc(Object::Pair(Value::Nil, Value::Nil, true))
            .unwrap();
        let functions = [Function {
            code: vec![Op::SyntaxPlan(Box::new(plan))].into(),
            ..Default::default()
        }];
        let token = crate::Cancellation::after_polls(8).0;
        let err = heap
            .collect_with_code(Worklist::new(), vec![0].into(), &functions, Some(&token))
            .expect_err("wide plan did not observe cancellation");
        assert_eq!(err.kind, crate::ErrorKind::Cancelled);
        assert_eq!(heap.collections, 0);
        assert!(heap.get(&old).is_ok());
        assert_eq!(
            heap.collect_with_code(Worklist::new(), vec![0].into(), &functions, None)
                .unwrap(),
            [true]
        );
        assert!(heap.get(&old).is_err());
    }
}

#[test]
fn wrapped_datum_stops_within_a_block_of_the_first_emitted_root() {
    struct Sink {
        token: crate::Cancellation,
        count: usize,
    }
    impl TraceSink<Value> for Sink {
        fn push(&mut self, _: Value) {
            self.count += 1;
            if self.count == 1 {
                self.token.cancel();
            }
        }
    }
    let token = crate::Cancellation::default();
    let mut sink = Sink {
        token: token.clone(),
        count: 0,
    };
    let object = Object::Syntax(triomphe::Arc::new(wrapped(Datum::Vector(
        vec![Datum::Embedded(Value::Nil); 8192],
        None,
    ))));
    let stopped = object.direct_children(&mut sink, Some(&token));
    assert!(
        (1..=64).contains(&sink.count),
        "copied {} roots after cancellation",
        sink.count
    );
    assert_eq!(stopped.unwrap_err().kind, crate::ErrorKind::Cancelled);
}

#[test]
fn syntax_objects_and_code_plans_yield_before_sweeping_and_keep_the_last_root() {
    for variant in 0..3 {
        let mut heap = Heap::new(32, 8 << 20);
        let keep = heap.alloc(Object::Eof).unwrap();
        let discard = heap.alloc(Object::Eof).unwrap();
        let mut items = vec![Datum::Unspecified; 8192];
        items[8191] = Datum::Embedded(keep.clone());
        let datum = Datum::Vector(items, None);
        let mut roots = Worklist::new();
        let mut code_roots = Worklist::new();
        let mut functions = vec![];
        match variant {
            0 => roots.push(heap.alloc(Object::Syntax(wrapped(datum).into())).unwrap()),
            1 => roots.push(
                heap.alloc(Object::SyntaxPlan(
                    Plan::Template(Template::Constant(Box::new(wrapped(datum)))).into(),
                ))
                .unwrap(),
            ),
            _ => {
                functions.push(Function {
                    code: vec![Op::SyntaxPlan(Box::new(Plan::Template(
                        Template::Constant(Box::new(wrapped(datum))),
                    )))]
                    .into(),
                    ..Default::default()
                });
                code_roots.push(0);
            }
        }
        heap.begin_collection(roots, code_roots, functions.len(), None)
            .unwrap();
        for _ in 0..200 {
            assert_eq!(
                heap.advance_collection(&functions, 1, None).unwrap(),
                CollectionProgress::Pending
            );
            assert_eq!(heap.collections, 0);
            assert!(heap.get(&keep).is_ok());
            assert!(heap.get(&discard).is_ok());
        }
        let mut done = false;
        for _ in 0..1000 {
            if heap.advance_collection(&functions, 1, None).unwrap() == CollectionProgress::Complete
            {
                done = true;
                break;
            }
        }
        assert!(done);
        assert_eq!(
            heap.finish_collection().unwrap(),
            vec![true; functions.len()]
        );
        assert!(heap.get(&keep).is_ok());
        assert!(heap.get(&discard).is_err());
    }
}

#[test]
fn heap_write_invalidates_a_suspended_syntax_walk_before_sweeping() {
    let mut heap = Heap::new(32, 8 << 20);
    let keep = heap.alloc(Object::Eof).unwrap();
    let root = heap
        .alloc(Object::Syntax(
            wrapped(Datum::Vector(
                vec![Datum::Embedded(keep.clone()); 8192],
                None,
            ))
            .into(),
        ))
        .unwrap();
    heap.begin_collection(vec![root.clone()].into(), Worklist::new(), 0, None)
        .unwrap();
    assert_eq!(
        heap.advance_collection(&[], 1, None).unwrap(),
        CollectionProgress::Pending
    );
    heap.alloc(Object::Eof).unwrap();
    assert_eq!(
        heap.advance_collection(&[], 1, None).unwrap(),
        CollectionProgress::Invalidated
    );
    assert_eq!(heap.collections, 0);
    assert!(heap.get(&keep).is_ok());
    heap.collect(vec![root]);
    assert!(heap.get(&keep).is_ok());
    assert_eq!(heap.collections, 1);
}
