use parrot_scheme_rust::{ErrorKind, Vm};

fn check() {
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
    assert_eq!(vm.eval(source).unwrap().values, ["#t"]);
    assert_eq!(
        vm.eval("(make-record-type-descriptor 'overflow leaf #f #f #f '#())")
            .unwrap_err()
            .kind,
        ErrorKind::Restriction
    );
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

fn main() {
    let kb: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    std::thread::Builder::new()
        .stack_size(kb * 1024)
        .spawn(check)
        .unwrap()
        .join()
        .unwrap();
    println!("128 ok, 129 restricted, recovery 42");
}
