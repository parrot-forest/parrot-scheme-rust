#![no_std]
#![no_main]

extern crate alloc;

mod memory_files;

use alloc::{boxed::Box, sync::Arc};
use core::alloc::{GlobalAlloc, Layout};
use core::fmt::Write;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};
use parrot_scheme_rust::{
    Cancellation, Datum, ErrorKind, LibrarySet, Limits, Number, ResourceLimits, RunState, Vm,
};
use spin::Mutex;
use talc::{ErrOnOom, Span, Talc};

struct SharedCase {
    id: &'static str,
    source: &'static str,
    output: &'static str,
    values: &'static [&'static str],
    error: Option<&'static str>,
    exit_status: Option<i32>,
}

include!(concat!(env!("OUT_DIR"), "/shared.rs"));

fn check_sliced_work_budget() {
    const WORK: u64 = 2000;
    let limits = Limits {
        resources: ResourceLimits {
            work_units: WORK,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut vm = Vm::with_libraries(limits, LibrarySet::only(&[]).unwrap()).unwrap();
    vm.start("(let loop () (loop))").unwrap();
    let mut used = vm.resources().work_units;
    let mut yields = 0;
    let mut maintenance_polls = 0;
    loop {
        let before = vm.statistics().instructions;
        match vm.run_slice(7) {
            Ok(RunState::Yielded) => {
                let next = vm.resources().work_units;
                if next == used {
                    assert_eq!(vm.statistics().instructions, before);
                    maintenance_polls += 1;
                    assert!(maintenance_polls < 100_000);
                    continue;
                }
                maintenance_polls = 0;
                assert!(used < next && next <= WORK);
                used = next;
                yields += 1;
            }
            Err(error) => {
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(error.message.contains("Work"));
                break;
            }
            Ok(RunState::Complete(_)) => panic!("loop completed before the work limit"),
        }
    }
    let final_used = vm.resources().work_units;
    assert!(yields >= 2 && used <= final_used);
    assert_eq!(final_used, WORK);
    let recovered = vm.eval("42").unwrap();
    assert_eq!(recovered.values, ["42"]);
    assert!((1..final_used).contains(&recovered.resources.work_units));
    let _ = writeln!(
        Console,
        "SLICED-WORK\t{WORK}\t{yields}\t{final_used}\t{}",
        recovered.resources.work_units
    );
}

fn check_reader_depth() {
    let limits = Limits::default();
    let depth = limits.syntax_depth;
    for n in [depth, depth + 1] {
        let source = "#;".repeat(n) + &" 0".repeat(n) + " 42";
        let mut reader =
            parrot_scheme_rust::DatumReader::new("nested.ss", &source, limits.clone()).unwrap();
        if n == depth {
            assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
            assert!(reader.read_next().unwrap().is_none());
        } else {
            let error = reader.read_next().unwrap_err();
            assert_eq!(error.kind, ErrorKind::Restriction);
            assert_eq!(error.offset, Some(2 * n));
        }
    }
    let _ = writeln!(Console, "COMMENT-DEPTH\t{depth}\t{}", depth + 1);
}

const FAIL_AT_BYTE: usize = 4096;
static REJECT_STREAM_ALLOC: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static STREAM_REJECTIONS: AtomicUsize = AtomicUsize::new(0);

fn reject_stream_allocation() -> bool {
    if REJECT_STREAM_ALLOC.load(Ordering::Relaxed) {
        STREAM_REJECTIONS.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    false
}

fn check_stream_recovery() {
    use core::cell::Cell;
    use parrot_scheme_rust::{DatumInput, Result, StreamDatumReader};
    struct Input<'a> {
        text: &'a str,
        at: &'a Cell<usize>,
    }
    impl DatumInput for Input<'_> {
        fn peek(&mut self, ahead: usize) -> Result<Option<char>> {
            Ok(self.text[self.at.get()..].chars().nth(ahead))
        }
        fn take(&mut self) -> Result<Option<char>> {
            let next = self.peek(0)?;
            if let Some(ch) = next {
                let at = self.at.get() + ch.len_utf8();
                self.at.set(at);
                if at == FAIL_AT_BYTE {
                    REJECT_STREAM_ALLOC.store(true, Ordering::Relaxed);
                }
            }
            Ok(next)
        }
    }
    let text = "x".repeat(FAIL_AT_BYTE) + "42 71";
    let at = Cell::new(0);
    let input = Input {
        text: &text,
        at: &at,
    };
    let mut reader = StreamDatumReader::from_borrowed_name(
        "stream.ss",
        input,
        Limits::default(),
        Cancellation::default(),
    )
    .unwrap();
    let result = reader.read_next();
    REJECT_STREAM_ALLOC.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert!(STREAM_REJECTIONS.load(Ordering::Relaxed) > 0);
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.offset, Some(FAIL_AT_BYTE));
    assert_eq!(at.get(), FAIL_AT_BYTE);
    let value = reader.read_next().unwrap().unwrap();
    assert_eq!(value.value.write(), "42");
    assert_eq!(value.span.start_byte, FAIL_AT_BYTE);
    assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "71");
    assert!(reader.read_next().unwrap().is_none());
    let _ = writeln!(
        Console,
        "STREAM-RECOVERY\t{FAIL_AT_BYTE}\t{}\t42\t71",
        STREAM_REJECTIONS.load(Ordering::Relaxed)
    );
}

// A scheduler poll can retire storage or traverse GC roots without advancing
// Scheme. Count the same language steps for both input sizes while giving
// maintenance a bounded number of single-poll slices to finish.
fn next_language_step(vm: &mut Vm) -> RunState {
    let before = vm.statistics().instructions;
    for _ in 0..100_000 {
        let state = vm.run_slice(1).unwrap();
        if !matches!(state, RunState::Yielded) || vm.statistics().instructions != before {
            return state;
        }
    }
    panic!("VM maintenance prevented Scheme progress");
}

fn check_utf_slices(vm: &mut Vm) {
    vm.eval("(define utf-input #f)").unwrap();
    for (width, encode, name) in [
        (1, true, "string->utf8"),
        (2, true, "string->utf16"),
        (4, true, "string->utf32"),
        (1, false, "utf8->string"),
        (2, false, "utf16->string"),
        (4, false, "utf32->string"),
    ] {
        let endian = if width == 1 { "" } else { " 'big" };
        let measure = if encode {
            "bytevector-length"
        } else {
            "string-length"
        };
        let program = alloc::format!("({measure} ({name} utf-input{endian}))");
        let mut yields = [0; 2];
        for (slot, len) in [260, 772].into_iter().enumerate() {
            let (input, expected) = if encode {
                (alloc::format!(r"(make-string {len} #\A)"), len * width)
            } else {
                (alloc::format!("(make-bytevector {len} 0)"), len / width)
            };
            vm.eval(&alloc::format!("(set! utf-input {input})"))
                .unwrap();
            vm.start(&program).unwrap();
            loop {
                match next_language_step(vm) {
                    RunState::Complete(result) => {
                        assert_eq!(result.values, [alloc::format!("{expected}")]);
                        break;
                    }
                    RunState::Yielded => {
                        yields[slot] += 1;
                        assert!(yields[slot] < 128);
                    }
                }
            }
        }
        assert_eq!(yields[1], yields[0] + 2);
        let _ = writeln!(Console, "UTF-SLICES\t{name}\t{}\t{}", yields[0], yields[1]);
    }
}

fn check_normalization_slices(vm: &mut Vm) {
    vm.eval("(define normalize-input #f)").unwrap();
    for form in ["nfd", "nfkd", "nfc", "nfkc"] {
        let mut yields = [0; 2];
        for (slot, count) in [4, 520].into_iter().enumerate() {
            vm.eval(&alloc::format!(
                "(set! normalize-input (string-append (make-string {count} (integer->char #x345)) (string (integer->char #x301))))"
            )).unwrap();
            vm.start(&alloc::format!(
                "(let ((s (string-normalize-{form} normalize-input))) (list (string-length s) (char->integer (string-ref s 0))))"
            )).unwrap();
            loop {
                match next_language_step(vm) {
                    RunState::Complete(result) => {
                        assert_eq!(result.values, [alloc::format!("({} 769)", count + 1)]);
                        break;
                    }
                    RunState::Yielded => {
                        yields[slot] += 1;
                        assert!(yields[slot] < 160);
                    }
                }
            }
        }
        assert!(yields[1] >= yields[0] + 5);
        let _ = writeln!(
            Console,
            "NORMALIZE-SLICES\t{form}\t{}\t{}",
            yields[0], yields[1]
        );
    }
}

fn check_bytevector_slices(vm: &mut Vm) {
    vm.eval("(define left (make-bytevector 513 0)) (define right (make-bytevector 513 0))")
        .unwrap();
    let mut yields = [0u32; 4];
    for (slot, index) in [Some(0), Some(256), Some(512), None]
        .into_iter()
        .enumerate()
    {
        if let Some(i) = index {
            vm.eval(&alloc::format!("(bytevector-u8-set! right {i} 1)"))
                .unwrap();
        }
        vm.start("(bytevector=? left right)").unwrap();
        loop {
            match next_language_step(vm) {
                RunState::Yielded => {
                    yields[slot] += 1;
                    assert!(yields[slot] < 128);
                }
                RunState::Complete(result) => {
                    assert_eq!(result.values, [if index.is_none() { "#t" } else { "#f" }]);
                    break;
                }
            }
        }
        if let Some(i) = index {
            vm.eval(&alloc::format!("(bytevector-u8-set! right {i} 0)"))
                .unwrap();
        }
    }
    let [first, middle, last, equal] = yields;
    assert_eq!([middle, last, equal], [first + 1, first + 2, last]);
    let _ = writeln!(
        Console,
        "BYTEVECTOR-SLICES\t{first}\t{middle}\t{last}\t{equal}"
    );
}

fn check_bytevector_copy_slices(vm: &mut Vm) {
    vm.eval("(define copy-source #f)").unwrap();
    let mut yields = [0u32; 2];
    for (slot, length) in [257, 769].into_iter().enumerate() {
        vm.eval(&alloc::format!("(set! copy-source (make-bytevector {length} 73)) (bytevector-u8-set! copy-source 256 39)")).unwrap();
        vm.start("(let ((b (bytevector-copy copy-source))) (list (bytevector-length b) (bytevector-u8-ref b 256)))").unwrap();
        loop {
            match next_language_step(vm) {
                RunState::Yielded => {
                    yields[slot] += 1;
                    assert!(yields[slot] < 128);
                }
                RunState::Complete(result) => {
                    assert_eq!(result.values, [alloc::format!("({length} 39)")]);
                    break;
                }
            }
        }
    }
    assert_eq!(yields[1], yields[0] + 2);
    let _ = writeln!(
        Console,
        "BYTEVECTOR-COPY-SLICES\t{}\t{}",
        yields[0], yields[1]
    );
}

fn check_list_shape_slices(vm: &mut Vm) {
    vm.eval("(define shape-input '()) (define shape-result 'saved)")
        .unwrap();
    for name in ["length", "list?"] {
        let source = alloc::format!("(set! shape-result ({name} shape-input)) shape-result");
        let mut yields = [0; 2];
        for (index, size) in [65, 385].into_iter().enumerate() {
            vm.eval(&alloc::format!(
                "(set! shape-input (let loop ((n {size}) (xs '()))
                   (if (= n 0) xs (loop (- n 1) (cons #t xs)))))"
            ))
            .unwrap();
            vm.start(&source).unwrap();
            loop {
                match next_language_step(vm) {
                    RunState::Yielded => {
                        yields[index] += 1;
                        assert!(yields[index] < 64);
                    }
                    RunState::Complete(result) => {
                        let expected = if name == "length" {
                            alloc::format!("{size}")
                        } else {
                            "#t".into()
                        };
                        assert_eq!(result.values, [expected]);
                        break;
                    }
                }
            }
        }
        assert_eq!(yields[1] - yields[0], 5);
        vm.eval("(set! shape-result 'saved)").unwrap();
        vm.start(&source).unwrap();
        let mut inside = 0;
        for _ in 0..yields[1] {
            assert!(matches!(next_language_step(vm), RunState::Yielded));
            if vm.debug_event().procedure == name {
                inside += 1;
                if inside == 3 {
                    break;
                }
            }
        }
        assert_eq!(inside, 3);
        vm.try_collect_garbage().unwrap();
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        vm.set_cancellation(Cancellation::default()).unwrap();
        assert_eq!(vm.eval("shape-result").unwrap().values, ["saved"]);
        let expected = if name == "length" { "385" } else { "#t" };
        assert_eq!(vm.eval(&source).unwrap().values, [expected]);
        let _ = writeln!(
            Console,
            "LIST-SHAPE\t{name}\t{}\t{}\t{inside}",
            yields[0], yields[1]
        );
    }
    vm.eval("(set! shape-input '())").unwrap();
}

fn check_list_conversion_slices(vm: &mut Vm) {
    vm.eval("(define conversion-source '())").unwrap();
    for (op, item, inspect) in [
        ("list->string", "#\\x", "string-length"),
        ("u8-list->bytevector", "17", "bytevector-length"),
    ] {
        let mut yields = [0; 2];
        for (i, n) in [65, 193].into_iter().enumerate() {
            vm.eval(&alloc::format!("(set! conversion-source (let loop ((n {n}) (xs '())) (if (= n 0) xs (loop (- n 1) (cons {item} xs)))))")).unwrap();
            vm.start(&alloc::format!("({inspect} ({op} conversion-source))"))
                .unwrap();
            loop {
                match next_language_step(vm) {
                    RunState::Yielded => {
                        yields[i] += 1;
                        assert!(yields[i] < 64);
                    }
                    RunState::Complete(out) => {
                        assert_eq!(out.values, [alloc::format!("{n}")]);
                        break;
                    }
                }
            }
        }
        assert_eq!(yields[1], yields[0] + 4);
        let _ = writeln!(
            Console,
            "LIST-CONVERSION\t{op}\t{}\t{}",
            yields[0], yields[1]
        );
    }
    vm.eval("(set! conversion-source '())").unwrap();
}

struct AbsentFileFixture;

impl parrot_scheme_rust::FileSystem for AbsentFileFixture {
    fn open(
        &self,
        _: &str,
        _: parrot_scheme_rust::FileOptions,
    ) -> parrot_scheme_rust::FileResult<Box<dyn parrot_scheme_rust::FileHandle>> {
        Err(parrot_scheme_rust::FileError {
            kind: parrot_scheme_rust::FileErrorKind::NotFound,
            message: "Absent fixture".into(),
        })
    }
    fn exists(&self, filename: &str) -> parrot_scheme_rust::FileResult<bool> {
        assert_eq!(filename, "parrot-scheme-fixed-absent-c077cc278bee");
        Ok(false)
    }
    fn delete(&self, filename: &str) -> parrot_scheme_rust::FileResult<()> {
        assert_eq!(filename, "parrot-scheme-fixed-absent-c077cc278bee");
        Err(parrot_scheme_rust::FileError {
            kind: parrot_scheme_rust::FileErrorKind::NotFound,
            message: "Absent fixture".into(),
        })
    }
}

fn profile_vm() -> Vm {
    if cfg!(feature = "base-profile") {
        Vm::with_libraries(Limits::default(), LibrarySet::only(&[]).unwrap()).unwrap()
    } else {
        Vm::default()
    }
}

fn shared_cases() {
    let mut passed = 0usize;
    for case in SHARED_CASES {
        let mut vm = profile_vm();
        if case.id == "java/core-syntax-control-contract/core-control-file-program-domain" {
            vm.set_filesystem(Some(Arc::new(AbsentFileFixture)))
                .unwrap();
        } else if case.id.starts_with("file-redirection/")
            || case.id.starts_with("directory-suffix/")
            || case.id.starts_with("nondirectory-prefix/")
            || case.id.starts_with("blocked-file-operations/")
            || case.id == "java/standard-library-phases/standard-library-rnrs-files"
        {
            vm.set_filesystem(Some(Arc::new(memory_files::MemoryFiles::default())))
                .unwrap();
        }
        let matches = match vm.eval(case.source) {
            Ok(result) => {
                let matches = case.error.is_none()
                    && result.output == case.output
                    && result.values == case.values
                    && result.exit_status == case.exit_status;
                if !matches {
                    let _ = writeln!(
                        Console,
                        "OBSERVED\t{}\toutput={:?}\tvalues={:?}\texit={:?}",
                        case.id, result.output, result.values, result.exit_status
                    );
                }
                matches
            }
            Err(error) => {
                let matches =
                    case.error == Some(error.kind.code()) && vm.captured_output() == case.output;
                if !matches {
                    let _ = writeln!(
                        Console,
                        "OBSERVED\t{}\terror={}\toutput={:?}",
                        case.id,
                        error,
                        vm.captured_output()
                    );
                }
                matches
            }
        };
        if matches {
            passed += 1;
        }
        let _ = writeln!(
            Console,
            "SHARED\t{}\t{}",
            case.id,
            if matches { "PASS" } else { "FAIL" }
        );
        drop(vm);
        assert_eq!(
            LIVE.load(Ordering::Relaxed),
            0,
            "shared case retained VM allocations"
        );
    }
    let _ = writeln!(Console, "SHARED-COMPLETE\t{}\t{passed}", SHARED_CASES.len());
    assert_eq!(passed, SHARED_CASES.len());
}

core::arch::global_asm!(
    ".syntax unified",
    ".thumb",
    ".section .vector_table,\"a\",%progbits",
    ".word _stack_top",
    ".word Reset",
    ".rept 14",
    ".word DefaultHandler",
    ".endr",
    ".section .text.Reset,\"ax\",%progbits",
    ".thumb_func",
    ".global Reset",
    "Reset:",
    "cpsid i",
    // Paint before entering Rust, while no active stack frames exist.
    "ldr r0, =_stack_bottom",
    "ldr r1, =_stack_top",
    "ldr r2, =0xa5a5a5a5",
    "1:",
    "str r2, [r0], #4",
    "cmp r0, r1",
    "blo 1b",
    "ldr r0, =0xe000ed88",
    "ldr r1, [r0]",
    "orr r1, r1, #0x00f00000",
    "str r1, [r0]",
    "dsb",
    "isb",
    "b firmware_main",
    ".thumb_func",
    ".global DefaultHandler",
    "DefaultHandler:",
    "b firmware_trap",
);

unsafe extern "C" {
    static mut _sbss: u8;
    static mut _ebss: u8;
    static mut _sdata: u8;
    static mut _edata: u8;
    static _sidata: u8;
    static mut _stack_bottom: u8;
    static mut _stack_top: u8;
    static mut _heap_start: u8;
    static mut _heap_end: u8;
    #[cfg(feature = "internal-heap")]
    static mut _internal_heap_start: u8;
    #[cfg(feature = "internal-heap")]
    static mut _internal_heap_end: u8;
}

struct Allocator(Mutex<Talc<ErrOnOom>>);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "oom-fail-stop")]
static REJECT_ALLOCATIONS: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if reject_stream_allocation() {
            return core::ptr::null_mut();
        }
        #[cfg(feature = "oom-fail-stop")]
        if REJECT_ALLOCATIONS.load(Ordering::Relaxed) {
            let _ = writeln!(
                Console,
                "OOM-INJECTED\t{}\t{}",
                layout.size(),
                layout.align()
            );
            return core::ptr::null_mut();
        }
        match unsafe { self.0.lock().malloc(layout) } {
            Ok(pointer) => {
                let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
                PEAK.fetch_max(live, Ordering::Relaxed);
                pointer.as_ptr()
            }
            Err(_) => {
                let _ = writeln!(
                    Console,
                    "ALLOC-FAILED\t{}\t{}\t{}",
                    layout.size(),
                    layout.align(),
                    LIVE.load(Ordering::Relaxed)
                );
                core::ptr::null_mut()
            }
        }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { self.0.lock().free(NonNull::new_unchecked(pointer), layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, bytes: usize) -> *mut u8 {
        if reject_stream_allocation() {
            return core::ptr::null_mut();
        }
        let mut heap = self.0.lock();
        let pointer = unsafe { NonNull::new_unchecked(pointer) };
        let replacement = if bytes <= layout.size() {
            unsafe { heap.shrink(pointer, layout, bytes) };
            Ok(pointer)
        } else {
            unsafe { heap.grow(pointer, layout, bytes) }
        };
        match replacement {
            Ok(pointer) => {
                let live = LIVE.fetch_sub(layout.size(), Ordering::Relaxed) - layout.size();
                LIVE.fetch_add(bytes, Ordering::Relaxed);
                PEAK.fetch_max(live + bytes, Ordering::Relaxed);
                pointer.as_ptr()
            }
            Err(_) => {
                let _ = writeln!(
                    Console,
                    "REALLOC-FAILED\t{}\t{bytes}\t{}",
                    layout.size(),
                    LIVE.load(Ordering::Relaxed)
                );
                core::ptr::null_mut()
            }
        }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator(Mutex::new(Talc::new(ErrOnOom)));

struct Console;

const STACK_PATTERN: u32 = 0xa5a5a5a5;
const STACK_GUARD_BYTES: usize = 256;

fn stack_watermark() -> (usize, usize, usize) {
    let bottom = core::ptr::addr_of_mut!(_stack_bottom) as usize;
    let top = core::ptr::addr_of_mut!(_stack_top) as usize;
    let mut first = bottom;
    while first < top && unsafe { core::ptr::read_volatile(first as *const u32) } == STACK_PATTERN {
        first += core::mem::size_of::<u32>();
    }
    (top - bottom, top - first, first - bottom)
}

fn check_stack_scanner() {
    let bottom = core::ptr::addr_of_mut!(_stack_bottom).cast::<u32>();
    let before = stack_watermark();
    assert!(before.2 >= STACK_GUARD_BYTES);
    unsafe { core::ptr::write_volatile(bottom, 0) };
    let damaged = stack_watermark();
    unsafe { core::ptr::write_volatile(bottom, STACK_PATTERN) };
    assert_eq!(damaged.2, 0);
    assert_eq!(damaged.1, damaged.0);
    assert!(stack_watermark().2 >= STACK_GUARD_BYTES);
    let _ = writeln!(Console, "STACK-CHECK\tPASS");
}

#[cfg(feature = "oom-fail-stop")]
fn inject_fatal_oom() {
    let _ = writeln!(Console, "OOM-PROBE\tARMED");
    REJECT_ALLOCATIONS.store(true, Ordering::Relaxed);
    let allocation = alloc::vec::Vec::<u8>::with_capacity(1024);
    core::hint::black_box(&allocation);
    panic!("OOM probe unexpectedly returned");
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for chunk in text.as_bytes().chunks(127) {
            let mut buffer = [0u8; 128];
            buffer[..chunk.len()].copy_from_slice(chunk);
            unsafe {
                core::arch::asm!("bkpt 0xab", inout("r0") 4usize => _,
                                 in("r1") buffer.as_ptr(), options(nostack));
            }
        }
        Ok(())
    }
}

fn exit(code: usize) -> ! {
    let arguments = [0x20026usize, code];
    unsafe {
        core::arch::asm!("bkpt 0xab", inout("r0") 0x20usize => _,
                         in("r1") arguments.as_ptr(), options(nostack));
    }
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    let _ = writeln!(Console, "PANIC\t{info}");
    exit(1)
}

#[unsafe(no_mangle)]
extern "C" fn firmware_trap() -> ! {
    let _ = writeln!(Console, "TRAP");
    exit(2)
}

#[unsafe(no_mangle)]
extern "C" fn firmware_main() -> ! {
    unsafe {
        let data = core::ptr::addr_of_mut!(_sdata);
        let data_len = core::ptr::addr_of_mut!(_edata) as usize - data as usize;
        core::ptr::copy_nonoverlapping(core::ptr::addr_of!(_sidata), data, data_len);
        let bss = core::ptr::addr_of_mut!(_sbss);
        let bss_len = core::ptr::addr_of_mut!(_ebss) as usize - bss as usize;
        core::ptr::write_bytes(bss, 0, bss_len);
        let heap = core::ptr::addr_of_mut!(_heap_start);
        let heap_len = core::ptr::addr_of_mut!(_heap_end) as usize - heap as usize;
        ALLOCATOR
            .0
            .lock()
            .claim(Span::from_base_size(heap, heap_len))
            .unwrap();
        #[cfg(feature = "internal-heap")]
        {
            let internal = core::ptr::addr_of_mut!(_internal_heap_start);
            let internal_len =
                core::ptr::addr_of_mut!(_internal_heap_end) as usize - internal as usize;
            ALLOCATOR
                .0
                .lock()
                .claim(Span::from_base_size(internal, internal_len))
                .unwrap();
        }
    }
    let _ = writeln!(Console, "BOOT\tcortex-m7\tno_std");
    check_stack_scanner();
    if cfg!(feature = "base-profile") {
        assert_eq!(
            core::ptr::addr_of_mut!(_heap_end) as usize
                - core::ptr::addr_of_mut!(_heap_start) as usize,
            1024 * 1024
        );
        let _ = writeln!(Console, "PROFILE\tbase\t1048576");
    }
    let mut vm = profile_vm();
    #[cfg(feature = "oom-fail-stop")]
    inject_fatal_oom();
    let mut count = 0usize;
    let mut passed = |name: &str| {
        count += 1;
        let _ = writeln!(Console, "CASE\t{name}\tPASS");
    };
    let cases = [
        (
            "big-integer",
            "(+ 9223372036854775807 1)",
            "9223372036854775808",
        ),
        ("rational", "(+ 1/3 1/6)", "1/2"),
        (
            "tail-call",
            "(let loop ((n 10000) (a 0)) (if (= n 0) a (loop (- n 1) (+ a 1))))",
            "10000",
        ),
        (
            "hygiene",
            "(let ((temp 40)) (let-syntax ((f (syntax-rules () ((_ x) (let ((temp 2)) (+ x temp)))))) (f temp)))",
            "42",
        ),
        (
            "syntax-case",
            "(let-syntax ((m (lambda (stx) (syntax-case stx () ((_ x) #'(+ x 1)))))) (m 41))",
            "42",
        ),
        (
            "multiple-values",
            "(call-with-values (lambda () (values 19 23)) +)",
            "42",
        ),
        (
            "dynamic-wind",
            "(let ((xs '())) (dynamic-wind (lambda () (set! xs (cons 'before xs))) (lambda () (set! xs (cons 'body xs))) (lambda () (set! xs (cons 'after xs)))) (reverse xs))",
            "(before body after)",
        ),
        (
            "continuation",
            "(call/cc (lambda (exit) (+ 1 (exit 42))))",
            "42",
        ),
        ("condition", "(guard (c (else 42)) (car 1))", "42"),
        (
            "record",
            "(let () (define-record-type point (fields x y)) (let ((p (make-point 19 23))) (+ (point-x p) (point-y p))))",
            "42",
        ),
        (
            "unicode",
            "(string-normalize-nfc \"e\\x301;\")",
            "\"\u{e9}\"",
        ),
        (
            "hashtable",
            "(let ((h (make-eqv-hashtable))) (hashtable-set! h 7 42) (hashtable-ref h 7 0))",
            "42",
        ),
        (
            "bytevector",
            "(let ((b (make-bytevector 4 0))) (bytevector-u16-set! b 0 42 (endianness big)) (bytevector-u16-ref b 0 (endianness big)))",
            "42",
        ),
        (
            "memory-port",
            "(call-with-string-output-port (lambda (p) (display \"scheme\" p) (newline p)))",
            "\"scheme\\n\"",
        ),
        ("r6rs-program", "(import (rnrs)) (assert 42)", "42"),
    ];
    for (name, source, expected) in cases {
        if cfg!(feature = "base-profile")
            && !matches!(
                name,
                "big-integer"
                    | "rational"
                    | "tail-call"
                    | "hygiene"
                    | "multiple-values"
                    | "dynamic-wind"
                    | "continuation"
            )
        {
            continue;
        }
        let result = vm.eval(source).unwrap();
        assert_eq!(result.values.len(), 1, "{name}");
        assert_eq!(result.values[0], expected, "{name}");
        passed(name);
    }
    let root = vm.eval("(list 19 23)").unwrap().objects.remove(0);
    vm.eval("42").unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.write_value(&root).unwrap(), "(19 23)");
    drop(root);
    passed("root-gc");
    let token = Cancellation::default();
    vm.set_cancellation(token.clone()).unwrap();
    vm.start("(let loop () (loop))").unwrap();
    assert!(matches!(vm.run_slice(128).unwrap(), RunState::Yielded));
    token.cancel();
    assert_eq!(vm.run_slice(128).unwrap_err().kind, ErrorKind::Cancelled);
    vm.set_cancellation(Cancellation::default()).unwrap();
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    drop(token);
    passed("cancel-recovery");
    vm.register("host-constant", |_| Ok(Datum::Number(Number::integer(42))))
        .unwrap();
    assert_eq!(vm.eval("(host-constant)").unwrap().values, ["42"]);
    passed("native-extension");
    check_list_shape_slices(&mut vm);
    passed("list-shape-slices");
    if !cfg!(feature = "base-profile") {
        check_bytevector_slices(&mut vm);
        passed("bytevector-equality-slices");
        check_bytevector_copy_slices(&mut vm);
        passed("bytevector-copy-slices");
        check_list_conversion_slices(&mut vm);
        passed("list-conversion-slices");
        check_utf_slices(&mut vm);
        passed("utf-conversion-slices");
        check_normalization_slices(&mut vm);
        passed("normalization-slices");
    }
    drop(vm);
    check_sliced_work_budget();
    passed("sliced-work-budget");
    check_reader_depth();
    passed("reader-comment-depth");
    check_stream_recovery();
    passed("stream-allocation-recovery");
    shared_cases();
    let live = LIVE.load(Ordering::Relaxed);
    let peak = PEAK.load(Ordering::Relaxed);
    assert_eq!(live, 0);
    let _ = writeln!(Console, "MEMORY\t{live}\t{peak}");
    let (total, used, untouched) = stack_watermark();
    assert_eq!(total, 1024 * 1024);
    assert!(used > 0 && untouched >= STACK_GUARD_BYTES);
    let _ = writeln!(
        Console,
        "STACK\t{total}\t{used}\t{untouched}\t{STACK_GUARD_BYTES}"
    );
    let _ = writeln!(Console, "COMPLETE\t{count}\tPASS");
    exit(0)
}
