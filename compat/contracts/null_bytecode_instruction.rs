fn main() {
    let _ = Function {
        code: Instructions(Some(triomphe::Arc::new(vec![None]))),
        ..Function::default()
    };
}
