#![allow(dead_code)]
// Build beside the SDK's tests/fixtures/heap_allocation_probe.rs.
include!("heap_allocation_probe.rs");

fn inject<T>(index: usize, persistent: bool, op: impl FnOnce() -> T) -> T {
    FAILED_BYTES.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = op();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed) != 0, index != 0);
    result
}

use parrot_scheme_rust::DebugBindings;
fn check(table: &DebugBindings, expected: &BTreeMap<String, String>) {
    assert_eq!(table.len(), expected.len());
    assert!(table.iter().eq(expected.iter()));
    assert!(table.keys().eq(expected.keys()));
    assert!(table.values().eq(expected.values()));
    assert!(table.into_iter().eq(expected.iter()));
    for (name, value) in expected {
        assert_eq!(table[name.as_str()], *value);
        assert_eq!(table.get(name), Some(value));
        assert!(table.contains_key(name));
    }
    assert!(!table.contains_key("missing"));
    assert_eq!(table.get("missing"), None);
}
fn scenario(size: usize, key: &str, deny: usize, persistent: bool) -> usize {
    let mut table = DebugBindings::new();
    let mut expected = BTreeMap::new();
    for i in 0..size {
        let k = format!("名{:04}", 2 * i);
        let v = format!("值{i}");
        expected.insert(k.clone(), v.clone());
        table.try_insert(k, v).unwrap();
    }
    let k = key.to_owned();
    let v = "新值".to_owned();
    let result = inject(deny, persistent, || table.try_insert(k, v));
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    let replaced = if deny == 0 {
        result.unwrap()
    } else {
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        check(&table, &expected);
        table.try_insert(key.to_owned(), "新值".into()).unwrap()
    };
    assert_eq!(replaced, expected.insert(key.to_owned(), "新值".into()));
    let allocs = inject(0, false, || {
        check(&table, &expected);
        PRINT_ALLOCATION.load(Ordering::Relaxed)
    });
    assert_eq!(allocs, 0);
    let iter = table.into_iter();
    assert_eq!(iter.len(), expected.len());
    assert!(iter.eq(expected.into_iter()));
    count
}
fn main() {
    limit_injection_to_current_thread();
    let cases = [
        (0, "名0000"),
        (4, "名0001"),
        (4, "名0011"),
        (32, "名0001"),
        (32, "名0031"),
        (32, "名0061"),
        (32, "名0063"),
        (128, "名0003"),
        (128, "名0031"),
        (128, "名0041"),
        (128, "名0256"),
        (128, "名0004"),
        (256, "名0257"),
        (256, "名0512"),
        (1024, "名1027"),
    ];
    let mut trials = 0;
    for (size, k) in cases {
        let count = scenario(size, k, 0, false);
        if k == "名0004" {
            assert_eq!(count, 0);
        }
        if size == 128 && k != "名0004" {
            assert_eq!(count, 2);
        }
        for persistent in [false, true] {
            for i in 1..=count {
                scenario(size, k, i, persistent);
                trials += 1;
            }
        }
        println!("size={size} key={k} requests={count}");
    }
    println!(
        "scenarios={} refusals={trials} recovered={trials}",
        cases.len()
    );
}
