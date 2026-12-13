#![cfg(feature = "std")]
use parrot_scheme_rust::{
    AsyncByteChannel, Channels, Engine, EngineConfig, ErrorKind, HostIoResult, IoCompletion,
    IoReply, OwnedChannels,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

#[derive(Clone, Copy, Default)]
struct Trace {
    size: usize,
    at: usize,
    seen: usize,
    last_size: usize,
    reject: bool,
    persistent: bool,
    matches: usize,
    denied: usize,
}
thread_local! {static ACTIVE:Cell<Option<Trace>>=const{Cell::new(None)};}
fn deny(size: usize) -> bool {
    ACTIVE.with(|cell| {
        let Some(mut t) = cell.get() else {
            return false;
        };
        t.seen += 1;
        t.last_size = size;
        t.matches += usize::from(size == t.size);
        let reject = t.reject
            && ((t.denied == 0 && (t.at == t.seen || (t.at == 0 && size == t.size)))
                || (t.persistent && t.denied > 0));
        t.denied += usize::from(reject);
        cell.set(Some(t));
        reject
    })
}
struct Allocator;
#[global_allocator]
static ALLOC: Allocator = Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if deny(l.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(l) }
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if deny(n) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(p, l, n) }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[derive(Default)]
struct Driver {
    writes: AtomicUsize,
    bytes: AtomicUsize,
    closes: AtomicUsize,
}
impl AsyncByteChannel for Driver {
    fn is_open(&self) -> bool {
        true
    }
    fn read(&self, _: usize, completion: IoCompletion) {
        completion(Ok(IoReply::Read(None)));
    }
    fn write(&self, bytes: parrot_scheme_rust::IoBytes, completion: IoCompletion) {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.bytes.fetch_add(bytes.len(), Ordering::SeqCst);
        completion(Ok(IoReply::Written(bytes.len())));
    }
    fn close(&self) -> HostIoResult<()> {
        self.closes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
fn engine(driver: &Arc<Driver>) -> Engine {
    let channels = Channels::shared(driver.clone());
    Engine::new(EngineConfig {
        host_io: Some(Arc::new(
            OwnedChannels::new(move || Ok(channels.clone()), Duration::from_secs(5)).unwrap(),
        )),
        ..Default::default()
    })
}
const PROGRAM: &str =
    "(import (rnrs)) (put-bytevector (standard-output-port) (make-bytevector 911 65)) #t";
#[test]
fn owned_output_publication_returns_resource_without_entering_driver() {
    // Discover the storage request on this target without relying on a private
    // layout or a 64-bit pointer size. The public VM path must match it once.
    ACTIVE.set(Some(Trace::default()));
    let calibration = parrot_scheme_rust::IoBytes::try_from_slice(&[65; 911]);
    let request = ACTIVE.replace(None).unwrap();
    drop(calibration.unwrap());
    assert_eq!(request.seen, 1);

    for reject in [false, true] {
        for persistent in [false, true] {
            if !reject && persistent {
                continue;
            }
            let driver = Arc::new(Driver::default());
            let mut engine = engine(&driver);
            let fiber = engine.start(PROGRAM).unwrap();
            ACTIVE.set(Some(Trace {
                size: request.last_size,
                reject,
                persistent,
                ..Default::default()
            }));
            let result = (|| {
                for _ in 0..10000 {
                    if fiber.run_slice(256)?.is_terminal() {
                        return fiber.result();
                    }
                }
                panic!("unfinished output")
            })();
            let trace = ACTIVE.replace(None).unwrap();
            eprintln!(
                "output reject={reject} seen={} matches={} denied={} writes={} bytes={}",
                trace.seen,
                trace.matches,
                trace.denied,
                driver.writes.load(Ordering::SeqCst),
                driver.bytes.load(Ordering::SeqCst)
            );
            if reject {
                assert!(trace.denied > 0);
                assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
                assert_eq!(driver.writes.load(Ordering::SeqCst), 0);
            } else {
                assert_eq!(result.unwrap().values, ["#t"]);
                assert_eq!(driver.bytes.load(Ordering::SeqCst), 911);
                assert_eq!(trace.matches, 1);
            }
            drop(fiber);
            if reject {
                assert_eq!(engine.evaluate(PROGRAM).unwrap().values, ["#t"]);
                assert_eq!(driver.bytes.load(Ordering::SeqCst), 911);
            }
            engine.close().unwrap();
            assert!(driver.closes.load(Ordering::SeqCst) > 0);
        }
    }
}

#[test]
fn io_bytes_denial_is_recoverable_and_clone_is_allocation_free() {
    use parrot_scheme_rust::IoBytes;
    for bytes in [&b""[..], &b"owned output"[..]] {
        for persistent in [false, true] {
            ACTIVE.set(Some(Trace {
                at: 1,
                reject: true,
                persistent,
                ..Default::default()
            }));
            let failed = IoBytes::try_from_slice(bytes);
            let trace = ACTIVE.replace(None).unwrap();
            assert!(trace.denied > 0);
            assert_eq!(failed.unwrap_err().kind, ErrorKind::Resource);
            let value = IoBytes::try_from_slice(bytes).unwrap();
            ACTIVE.set(Some(Trace {
                at: 1,
                reject: true,
                persistent: true,
                ..Default::default()
            }));
            let cloned = value.clone();
            let same = IoBytes::ptr_eq(&value, &cloned);
            drop(value);
            let content = cloned.as_ref() == bytes;
            drop(cloned);
            let trace = ACTIVE.replace(None).unwrap();
            assert!(same && content);
            assert_eq!(trace.seen, 0);
            assert_eq!(trace.denied, 0);
        }
    }
}

#[test]
fn io_bytes_retained_on_another_thread_outlives_original_input() {
    use parrot_scheme_rust::IoBytes;
    let mut input = vec![0, 255, 195, 169];
    let bytes = IoBytes::try_from_slice(&input).unwrap();
    input.fill(7);
    drop(input);
    let extra = bytes.clone();
    std::thread::spawn(move || {
        drop(extra);
        assert_eq!(&*bytes, [0, 255, 195, 169]);
    })
    .join()
    .unwrap();
}
