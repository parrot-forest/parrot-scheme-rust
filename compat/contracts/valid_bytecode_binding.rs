fn main() {
    let function = Function {
        code: vec![Op::BindValues {
            function: 0,
            groups: triomphe::Arc::new(vec![(vec!["x".into()], Some("rest".into()))]),
            tail: true,
        }].into(),
        ..Function::default()
    };
    assert!(matches!(&function.code[..], [Op::BindValues { .. }]));
}
