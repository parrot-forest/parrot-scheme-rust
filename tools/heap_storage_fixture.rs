// Included only in a disposable measurement copy of the library.
#[cfg(feature = "test-support")]
pub fn exercise_slot_storage(count: usize, mut sample: impl FnMut(usize)) {
    use heap::{CollectionProgress, Heap, Object, Value};
    let mut heap = Heap::new(count + 1, usize::MAX / 2);
    sample(0);
    for i in 0..count {
        assert_eq!(heap.alloc(Object::Eof).unwrap(), Value::Object(i));
    }
    sample(1);
    heap.begin_empty_collection(0, None).unwrap();
    heap.supply_collection_roots(&mut gc_work::Worklist::new(), &mut gc_work::Worklist::new())
        .unwrap();
    sample(2);
    while heap.advance_collection(&[], 1, None).unwrap() != CollectionProgress::Complete {}
    sample(3);
    heap.finish_collection().unwrap();
    assert_eq!(heap.live, 0);
    sample(4);
    for i in (0..count).rev() {
        assert_eq!(heap.alloc(Object::Eof).unwrap(), Value::Object(i));
    }
    sample(5);
    drop(heap);
    sample(6);
}
