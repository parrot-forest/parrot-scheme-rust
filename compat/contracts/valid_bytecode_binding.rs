fn main() {
    let function = Function {
        code: Instructions(Some(triomphe::Arc::new(vec![Op::BindValues {
            function: 0,
            groups: triomphe::Arc::new(vec![(vec!["x".into()], Some("rest".into()))]),
            tail: true,
        }]))),
        ..Function::default()
    };
    assert!(matches!(&function.code[..], [Op::BindValues { .. }]));
}
