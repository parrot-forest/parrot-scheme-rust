//! Failure injection at the instruction and procedure entry points.
use super::*;
use triomphe::Arc;

pub struct BytecodeObjectsProbe {
    vm: Vm,
    kind: u8,
    target: Value,
    args: Bundle,
    input: Datum,
    marker: Arc<str>,
}
impl BytecodeObjectsProbe {
    pub fn new(kind: u8, width: usize) -> Result<Self> {
        let mut vm = Vm::default();
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        let marker = Arc::<str>::from("operand-storage");
        let value = Value::Symbol(marker.clone().into());
        let names: Vec<_> = (0..width).map(|index| alloc::format!("a{index}")).collect();
        let mut args = Vec::new();
        let mut target = Value::Nil;
        let mut input = Datum::Unspecified;
        match kind {
            0 | 1 | 4 | 5 => {
                let (op, stack) = match kind {
                    0 => (Op::CaseLambda(width), vec![vec![value]; width]),
                    1 => (
                        Op::BindValues {
                            function: 0,
                            groups: vec![(names, None)].into(),
                            tail: false,
                        },
                        vec![vec![value; width]],
                    ),
                    4 => (
                        Op::BindValues {
                            function: 0,
                            groups: vec![(names, None), (vec![], None)].into(),
                            tail: false,
                        },
                        vec![vec![value.clone(); width], vec![value; width]],
                    ),
                    _ => (Op::CaseLambda(width + 1), {
                        let mut stack = vec![vec![value.clone(); width]];
                        stack.extend((0..width).map(|_| vec![value.clone()]));
                        stack
                    }),
                };
                let function = vm.functions.len();
                vm.functions.push(Function {
                    code: vec![op].into(),
                    ..Function::default()
                });
                vm.replace_frames(vec![Frame::Code {
                    function,
                    ip: 0,
                    env: vm.global.clone(),
                    stack,
                }]);
            }
            2 => {
                let function = vm.functions.len();
                vm.functions.push(Function {
                    params: names,
                    ..Function::default()
                });
                target = vm.heap.alloc(Object::Closure {
                    function,
                    env: vm.global.clone(),
                })?;
                args = vec![value; width];
            }
            3 => {
                let row = || vec![Datum::symbol("field"); width];
                let mut nested = row();
                nested.push(Datum::Number(crate::Number::integer(2147483647)));
                let mut outer = row();
                outer.push(Datum::List(
                    row(),
                    Some(alloc::boxed::Box::new(Datum::Vector(nested))),
                ));
                input = Datum::Vector(outer);
            }
            _ => unreachable!(),
        }
        vm.drain_execution_retirement(None)?;
        vm.heap.prepare_vector_allocation_probe()?;
        Ok(Self {
            vm,
            kind,
            target,
            args,
            input,
            marker,
        })
    }
    pub fn perform(&mut self) -> Result<()> {
        match self.kind {
            2 => self
                .vm
                .invoke(self.target.clone(), core::mem::take(&mut self.args)),
            3 => self.vm.import(&self.input, true, 0).map(|_| ()),
            _ => self.vm.step(&mut None),
        }
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.marker)
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.cancel();
        assert_eq!(self.vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        self.vm.try_collect_garbage()?;
        assert_eq!(
            self.vm
                .eval("(let-values (((x y) (values kept 1))) ((case-lambda ((v) v)) (+ x y)))")?
                .values,
            ["43"]
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytecode_objects_arity_failure_retains_groups_and_completed_bindings() {
        let width = 4096;
        let mut p = BytecodeObjectsProbe::new(4, width).unwrap();
        assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Arity);
        assert_eq!(p.references(), 1 + 3 * width);
        let instructions = p.vm.stats.instructions;
        loop {
            let before = p.references();
            let done = p.advance().unwrap();
            assert!(before - p.references() <= 64);
            assert_eq!(instructions, p.vm.stats.instructions);
            if done {
                break;
            }
        }
        assert_eq!(p.references(), 1);
        p.recover().unwrap();
    }

    #[test]
    fn bytecode_objects_case_arity_retains_rejected_bundle_and_collected_clauses() {
        let width = 4096;
        let mut p = BytecodeObjectsProbe::new(5, width).unwrap();
        assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Values);
        assert_eq!(p.references(), 1 + 2 * width);
        while !p.advance().unwrap() {}
        assert_eq!(p.references(), 1);
        p.recover().unwrap();
    }
}
