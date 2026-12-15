use parrot_scheme_rust::{RunState, Vm};

fn check() {
    eprintln!("init");
    let mut vm = Vm::default();
    let source = r#"
      (import (rnrs) (rnrs records procedural))
      (define (make-chain n)
        (let loop ((i n) (parent #f))
          (if (= i 0)
              parent
              (loop (- i 1)
                    (make-record-type-descriptor 'node parent #f #f #f '#())))))
      (define leaf (make-chain 128))
      (define cd (make-record-constructor-descriptor leaf #f #f))
      (if cd #t #f)"#;
    eprintln!("start");
    vm.start(source).unwrap();
    eprintln!("run");
    loop {
        if let RunState::Complete(result) = vm.run_slice(4096).unwrap() {
            assert_eq!(result.values, ["#t"]);
            break;
        }
    }
    eprintln!("recovery");
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    eprintln!("drop");
}

fn main() {
    let kb: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    std::thread::Builder::new()
        .stack_size(kb * 1024)
        .spawn(check)
        .unwrap()
        .join()
        .unwrap();
}
