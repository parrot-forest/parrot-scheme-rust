#[cfg(test)]
mod record_depth_heap_probe {
    use super::*;

    #[test]
    fn implicit_constructors_release_every_partial_chain() {
        let mut vm = Vm::default();
        vm.eval(
            "(define leaf
               (let loop ((n 128) (parent #f))
                 (if (= n 0) parent
                     (loop (- n 1)
                           (make-record-type-descriptor 'layer parent #f #f #f '#())))))",
        )
        .unwrap();
        vm.try_collect_garbage().unwrap();
        let leaf = vm.lookup(&vm.global, "leaf").unwrap();
        let live = vm.heap.live;
        for allowed in 0..MAX_RECORD_DEPTH {
            let old = vm.heap.set_test_object_limit(live + allowed);
            let failure = make_rcd(&mut vm, leaf.clone(), None, None).unwrap_err();
            vm.heap.set_test_object_limit(old);
            assert_eq!(failure.kind, ErrorKind::Resource);
            assert_eq!(vm.heap.live, live + allowed);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.heap.live, live);
            assert_eq!(vm.lookup(&vm.global, "leaf").unwrap(), leaf);
            let result = make_rcd(&mut vm, leaf.clone(), None, None).unwrap();
            assert!(matches!(
                vm.heap.get(&result).unwrap(),
                Object::ConstructorDescriptor { .. }
            ));
            assert_eq!(vm.heap.live, live + MAX_RECORD_DEPTH);
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.heap.live, live);
        }
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    }
}
