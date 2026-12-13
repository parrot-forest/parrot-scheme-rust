#![cfg(all(feature = "test-support", feature = "std"))]

use parrot_scheme_rust::{ErrorKind, Limits, OsFileSystem, Vm};

#[test]
fn vm_filesystem_session_failure_returns_resource_and_retry_is_clean() {
    let _lock = parrot_scheme_rust::test_support::lock();
    parrot_scheme_rust::test_support::fail_next_filesystem_arc();
    let error = match Vm::new(Limits::default()) {
        Ok(_) => panic!("file system session allocation must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "File system session allocation failed");

    let mut vm = Vm::new(Limits::default()).expect("retry must build a clean VM");
    assert_eq!(vm.eval("42").unwrap().values, ["42"]);

    parrot_scheme_rust::test_support::fail_next_filesystem_arc();
    let error = match OsFileSystem::in_directory(".") {
        Ok(_) => panic!("directory handle must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), std::io::ErrorKind::OutOfMemory);
    let _ = OsFileSystem::in_directory(".").expect("directory retry must succeed");
}
