pub fn check_output_probe(kind: usize, arm: fn(), disarm: fn()) -> Result<()> {
    let mut vm = Vm::default();
    vm.eval("(define kept 42)")?;
    let limits = Limits::default();
    let mut expansion = Expansion::with_token(crate::Cancellation::try_new()?);
    let mut c = probe_compiler(&limits, &mut expansion);
    let width = 257;
    let value = match kind {
        0 => vm.heap.alloc(Object::String(vec!['😀'; width], true))?,
        1 => vm
            .heap
            .alloc(Object::Vector(vec![Value::Boolean(true); width], true))?,
        2 => vm.list(&vec![Value::Boolean(true); width], Value::Nil, true)?,
        _ => Value::Nil,
    };
    let ds = (0..width)
        .map(|_| Datum::Boolean(true, None))
        .collect::<Vec<_>>();
    let d = if kind == 3 {
        Datum::List(ds, None, None)
    } else {
        Datum::Vector(ds, None)
    };
    let ctx = Context::default();
    let mut perform = || {
        let mut marks = OutputMarks::default();
        let mut active = Default::default();
        if kind < 3 {
            c.transformer_output(&vm, &value, &mut marks, &mut active, &mut 0, 0)
        } else {
            c.output_datum(&vm, &d, &ctx, &mut marks, &mut active, &mut 0, 0)
        }
    };
    arm();
    let outcome = perform();
    disarm();
    let check = |x: Datum| match x {
        Datum::Literal(crate::Datum::String(x), _) => assert_eq!(x, "😀".repeat(width)),
        Datum::List(v, None, _) | Datum::Vector(v, _) => assert_eq!(v.len(), width),
        _ => panic!("unexpected output"),
    };
    let error = match outcome {
        Ok(x) => {
            check(x);
            None
        }
        Err(e) => {
            check(perform()?);
            Some(e)
        }
    };
    vm.try_collect_garbage()?;
    assert_eq!(vm.eval("kept")?.values, ["42"]);
    if let Some(e) = error {
        return Err(e);
    }
    Ok(())
}
