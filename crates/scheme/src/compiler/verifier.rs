use super::{CompileSlice, Function, Op};
use crate::{Cancellation, Error, ErrorKind, Result, resources::ResourceBudget};
use alloc::vec::Vec;
use core::num::NonZeroUsize;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Closure,
    Procedure,
    Single,
    Bundle,
}
struct Node {
    kind: Kind,
    tail: usize,
    height: usize,
}
#[derive(Clone, Copy, Default)]
struct State {
    stack: Option<usize>,
    queued: bool,
}
struct Flow<'a> {
    nodes: Vec<Node>,
    states: Vec<State>,
    pending: Vec<usize>,
    cancellation: &'a Cancellation,
    budget: Option<&'a ResourceBudget>,
}
impl Flow<'_> {
    fn tick(&self) -> Result<()> {
        self.cancellation.check()?;
        if let Some(budget) = self.budget {
            budget.work(1)?;
        }
        Ok(())
    }
    fn allocate(&self, bytes: usize) -> Result<()> {
        self.cancellation.check()?;
        if let Some(budget) = self.budget {
            budget.allocate(bytes as u64)?;
        }
        Ok(())
    }
    fn push(&mut self, kind: Kind, tail: usize) -> Result<usize> {
        self.allocate(32)?;
        self.nodes
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Verifier stack allocation failed"))?;
        let index = self.nodes.len();
        self.nodes.push(Node {
            kind,
            tail,
            height: self.nodes[tail].height + 1,
        });
        Ok(index)
    }
    async fn merge(&mut self, pc: usize, incoming: usize, slice: &mut CompileSlice) -> Result<()> {
        slice.step(self.cancellation).await?;
        self.tick()?;
        let Some(state) = self.states.get(pc).copied() else {
            return Err(Error::try_message(
                ErrorKind::Verify,
                "Control falls off the function",
            ));
        };
        let mut changed = state.stack.is_none();
        let stack = if let Some(old) = state.stack {
            if self.nodes[old].height != self.nodes[incoming].height {
                return Err(Error::try_message(
                    ErrorKind::Verify,
                    "Inconsistent stack height at control-flow join",
                ));
            }
            let (mut a, mut b, mut depth) = (old, incoming, 0usize);
            while a != b {
                slice.step(self.cancellation).await?;
                self.tick()?;
                changed |= self.nodes[b].kind > self.nodes[a].kind;
                a = self.nodes[a].tail;
                b = self.nodes[b].tail;
                depth += 1;
            }
            if changed {
                self.allocate(depth)?;
                let mut joined = Vec::new();
                joined
                    .try_reserve_exact(depth)
                    .map_err(|_| Error::allocation_failed("Verifier join allocation failed"))?;
                let (mut a, mut b) = (old, incoming);
                for _ in 0..depth {
                    slice.step(self.cancellation).await?;
                    self.tick()?;
                    joined.push(self.nodes[a].kind.max(self.nodes[b].kind));
                    a = self.nodes[a].tail;
                    b = self.nodes[b].tail;
                }
                for kind in joined.into_iter().rev() {
                    slice.step(self.cancellation).await?;
                    a = self.push(kind, a)?;
                }
                a
            } else {
                old
            }
        } else {
            incoming
        };
        if changed && !state.queued {
            self.pending
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Verifier queue allocation failed"))?;
            self.states[pc].queued = true;
            self.pending.push(pc);
        }
        self.states[pc].stack = Some(stack);
        Ok(())
    }
}

const SCAN_SLOTS: usize = 256;

async fn state_table_sliced(
    count: usize,
    cancellation: &Cancellation,
    slice: &mut CompileSlice,
) -> Result<Vec<State>> {
    cancellation.check()?;
    let mut states = Vec::new();
    states
        .try_reserve_exact(count)
        .map_err(|_| Error::allocation_failed("Verifier state table allocation failed"))?;
    while states.len() < count {
        slice.step(cancellation).await?;
        cancellation.check()?;
        states.resize(
            count.min(states.len().saturating_add(SCAN_SLOTS)),
            State::default(),
        );
    }
    Ok(states)
}

pub(super) async fn verify_sliced(
    functions: &[Function],
    cancellation: &Cancellation,
    budget: Option<&ResourceBudget>,
    steps: NonZeroUsize,
    policy: Option<&crate::EngineSecurityPolicy>,
) -> Result<()> {
    cancellation.check()?;
    let mut slice = CompileSlice::new(steps);
    let mut instructions = 0usize;
    for function in functions {
        slice.step(cancellation).await?;
        cancellation.check()?;
        if let Some(policy) = policy {
            crate::security::verify_function_policy(function, policy)?;
        }
        let fail = |ip: usize, message: &str| {
            let opcode = function
                .code
                .get(ip)
                .map(|op| op.descriptor().opcode)
                .unwrap_or("<code>");
            let error = Error::try_formatted_message(
                ErrorKind::Verify,
                format_args!("{opcode}: {message}"),
            );
            match function.locations.get(ip).and_then(Option::as_ref) {
                Some(span) => error.with_span(span.clone()),
                None => error,
            }
        };
        if function.code.is_empty() {
            return Err(fail(0, "Empty bytecode function"));
        }
        instructions = instructions.saturating_add(function.code.len());
        if instructions > 100_000 {
            return Err(fail(0, "Compiled instruction limit exceeded"));
        }
        for slots in function.params.chunks(SCAN_SLOTS) {
            slice.step(cancellation).await?;
            cancellation.check()?;
            if slots.iter().any(|slot| !function.locals.contains_key(slot)) {
                return Err(fail(0, "Invalid parameter slots"));
            }
        }
        if function
            .rest
            .as_ref()
            .is_some_and(|slot| !function.locals.contains_key(slot))
        {
            return Err(fail(0, "Invalid parameter slots"));
        }
        if let Some(budget) = budget {
            budget.allocate(96)?;
            budget.work(function.code.len() as u64)?;
        }
        for (ip, op) in function.code.iter().enumerate() {
            slice.step(cancellation).await?;
            cancellation.check()?;
            match op {
                Op::Jump(target) | Op::JumpFalse(target) if *target >= function.code.len() => {
                    return Err(fail(ip, "Jump target is outside the function"));
                }
                Op::Closure(target)
                | Op::BindValues {
                    function: target, ..
                }
                | Op::InvokeLibrary {
                    function: Some(target),
                    ..
                } if *target >= functions.len() => {
                    return Err(fail(ip, "Function reference is outside the program"));
                }
                Op::Call(count, _) | Op::CaseLambda(count) if *count > 65536 => {
                    return Err(fail(ip, "Invalid argument count"));
                }
                _ => {}
            }
        }
        if let Some(budget) = budget {
            budget.allocate(function.code.len() as u64 * 48)?;
        }
        // Arena indexes share immutable stack tails and drop without recursive destruction.
        let mut nodes = Vec::new();
        nodes
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Verifier stack allocation failed"))?;
        nodes.push(Node {
            kind: Kind::Single,
            tail: 0,
            height: 0,
        });
        let mut flow = Flow {
            nodes,
            states: state_table_sliced(function.code.len(), cancellation, &mut slice).await?,
            pending: Vec::new(),
            cancellation,
            budget,
        };
        flow.merge(0, 0, &mut slice).await?;
        while let Some(ip) = flow.pending.pop() {
            slice.step(cancellation).await?;
            flow.tick()?;
            flow.states[ip].queued = false;
            let mut stack = flow.states[ip].stack.unwrap();
            let height = flow.nodes[stack].height;
            let (required, produced, terminal) = match &function.code[ip] {
                Op::Constant(_)
                | Op::Load(_)
                | Op::LoadLocal(_, _)
                | Op::Standard(_)
                | Op::Builtin(_)
                | Op::NativeHost(_)
                | Op::SyntaxPlan(_)
                | Op::Closure(_) => (0, 1, false),
                Op::Declare(_) | Op::InvokeLibrary { .. } | Op::Jump(_) => (0, 0, false),
                Op::Define(_)
                | Op::Initialize(_)
                | Op::Set(_)
                | Op::SetLocal(_, _)
                | Op::CaseMatch(_) => (1, 1, false),
                Op::Pop | Op::JumpFalse(_) => (1, 0, false),
                Op::Dup => (1, 2, false),
                Op::Swap => (2, 2, false),
                Op::CaseLambda(n) => (*n, 1, false),
                Op::BindValues { groups, tail, .. } => (groups.len(), 1, *tail),
                Op::Call(n, tail) => (
                    n.checked_add(1)
                        .ok_or_else(|| fail(ip, "Call operand overflow"))?,
                    1,
                    *tail,
                ),
                Op::Return => {
                    if height != 1 {
                        return Err(fail(ip, "Return requires exactly one value bundle"));
                    }
                    (1, 0, true)
                }
            };
            if height < required {
                return Err(fail(ip, "Operand stack underflow"));
            }
            if terminal && height != required {
                return Err(fail(ip, "Unbalanced return stack"));
            }
            if terminal {
                continue;
            }
            let next = height
                .checked_sub(required)
                .and_then(|h| h.checked_add(produced))
                .ok_or_else(|| fail(ip, "Operand stack overflow"))?;
            if next > 65536 {
                return Err(fail(ip, "Operand stack limit exceeded"));
            }
            match &function.code[ip] {
                Op::Closure(_) => stack = flow.push(Kind::Closure, stack)?,
                Op::Constant(_)
                | Op::Load(_)
                | Op::LoadLocal(_, _)
                | Op::Standard(_)
                | Op::Builtin(_)
                | Op::NativeHost(_)
                | Op::SyntaxPlan(_) => stack = flow.push(Kind::Single, stack)?,
                Op::Define(_)
                | Op::Initialize(_)
                | Op::Set(_)
                | Op::SetLocal(_, _)
                | Op::CaseMatch(_) => {
                    stack = flow.push(Kind::Single, flow.nodes[stack].tail)?
                }
                Op::Pop | Op::JumpFalse(_) => stack = flow.nodes[stack].tail,
                Op::Dup => stack = flow.push(flow.nodes[stack].kind, stack)?,
                Op::Swap => {
                    let first = &flow.nodes[stack];
                    let second = &flow.nodes[first.tail];
                    let (a, b, tail) = (first.kind, second.kind, second.tail);
                    let changed = flow.push(a, tail)?;
                    stack = flow.push(b, changed)?;
                }
                Op::CaseLambda(count) => {
                    for _ in 0..*count {
                        slice.step(cancellation).await?;
                        flow.tick()?;
                        if flow.nodes[stack].kind != Kind::Closure {
                            return Err(fail(ip, "CASE_LAMBDA requires compiler-created closures"));
                        }
                        stack = flow.nodes[stack].tail;
                    }
                    stack = flow.push(Kind::Procedure, stack)?;
                }
                Op::Call(_, false) | Op::BindValues { tail: false, .. } => {
                    for _ in 0..required {
                        slice.step(cancellation).await?;
                        flow.tick()?;
                        stack = flow.nodes[stack].tail;
                    }
                    stack = flow.push(Kind::Bundle, stack)?;
                }
                _ => {}
            }
            match function.code[ip] {
                Op::Jump(target) => flow.merge(target, stack, &mut slice).await?,
                Op::JumpFalse(target) => {
                    flow.merge(target, stack, &mut slice).await?;
                    flow.merge(ip + 1, stack, &mut slice).await?;
                }
                _ => flow.merge(ip + 1, stack, &mut slice).await?,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Datum;
    use alloc::vec;
    use alloc::vec::Vec;
    fn verify(
        functions: &[Function],
        cancellation: &Cancellation,
        budget: Option<&ResourceBudget>,
    ) -> Result<()> {
        crate::arithmetic_slice::finish(verify_sliced(
            functions,
            cancellation,
            budget,
            NonZeroUsize::MAX,
            None,
        ))
    }

    fn state_table(count: usize, cancellation: &Cancellation) -> Result<Vec<State>> {
        crate::arithmetic_slice::finish(state_table_sliced(
            count,
            cancellation,
            &mut CompileSlice::new(NonZeroUsize::MAX),
        ))
    }

    #[test]
    fn sliced_verification_reuses_flow_state_and_checks_cancel_on_resume() {
        use core::{
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let mut code = vec![Op::Constant(Datum::Boolean(true)); 500];
        code.extend((1..500).map(|_| Op::Pop));
        code.push(Op::Return);
        let functions = [function(code)];
        let token = Cancellation::default();
        let reference = ResourceBudget::new(Default::default()).unwrap();
        verify(&functions, &token, Some(&reference)).unwrap();
        let budget = ResourceBudget::new(Default::default()).unwrap();
        let mut cx = Context::from_waker(Waker::noop());
        let width = NonZeroUsize::new(16).unwrap();
        let mut future = pin!(verify_sliced(
            &functions,
            &token,
            Some(&budget),
            width,
            None
        ));
        let mut yields = 0;
        loop {
            match future.as_mut().poll(&mut cx) {
                Poll::Ready(value) => {
                    value.unwrap();
                    break;
                }
                Poll::Pending => yields += 1,
            }
        }
        assert!(yields > 100);
        assert_eq!(budget.usage(), reference.usage());
        let interrupted = ResourceBudget::new(Default::default()).unwrap();
        let mut future = pin!(verify_sliced(
            &functions,
            &token,
            Some(&interrupted),
            width,
            None
        ));
        while interrupted.usage().work_units <= functions[0].code.len() as u64 {
            assert!(future.as_mut().poll(&mut cx).is_pending());
        }
        token.cancel();
        assert!(
            matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(e)) if e.kind == ErrorKind::Cancelled)
        );
        verify(&functions, &Cancellation::default(), None).unwrap();
    }

    fn rejects(code: Vec<Op>) {
        let function = Function {
            code: code.into(),
            ..Default::default()
        };
        assert_eq!(
            verify(&[function], &Cancellation::default(), None)
                .unwrap_err()
                .kind,
            ErrorKind::Verify
        );
    }
    #[test]
    fn a_wide_case_lambda_yields_while_checking_its_clauses() {
        use core::{
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let clauses = 512;
        let mut code = vec![Op::Closure(1); clauses];
        code.extend([Op::CaseLambda(clauses), Op::Return]);
        let functions = [function(code), child()];
        let token = Cancellation::default();
        let budget = ResourceBudget::new(Default::default()).unwrap();
        let mut cx = Context::from_waker(Waker::noop());
        let mut future = pin!(verify_sliced(
            &functions,
            &token,
            Some(&budget),
            NonZeroUsize::new(16).unwrap(),
            None,
        ));
        let mut previous = 0;
        loop {
            let result = future.as_mut().poll(&mut cx);
            let now = budget.usage().work_units;
            // 函数入口一次计入指令总数，此后每片只检查有限个栈节点。
            if previous >= functions[0].code.len() as u64 {
                assert!(now - previous <= 16 + functions[1].code.len() as u64);
            }
            previous = now;
            if let Poll::Ready(done) = result {
                done.unwrap();
                break;
            }
        }
    }

    #[test]
    fn cancellation_during_parameter_checks_precedes_a_late_invalid_slot() {
        let mut f = function(vec![Op::Constant(Datum::Boolean(true)), Op::Return]);
        f.params = vec!["slot".into(); 8192];
        f.rest = Some("missing".into());
        f.locals
            .try_set(
                "slot".into(),
                "slot".into(),
                "Cannot construct verifier test locals",
            )
            .unwrap();
        let token = Cancellation::after_polls(4).0;
        let error = verify(core::slice::from_ref(&f), &token, None).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(
            verify(&[f], &Cancellation::default(), None)
                .unwrap_err()
                .kind,
            ErrorKind::Verify
        );
    }

    #[test]
    fn state_table_reserves_fallibly_and_checks_each_initialization_block() {
        let token = Cancellation::after_polls(4).0;
        assert_eq!(
            state_table(8 * SCAN_SLOTS, &token).err().unwrap().kind,
            ErrorKind::Cancelled
        );
        assert_eq!(
            state_table(usize::MAX, &Cancellation::default())
                .err()
                .unwrap()
                .kind,
            ErrorKind::Resource
        );
        for count in [0, 1, SCAN_SLOTS, SCAN_SLOTS + 1] {
            let states = state_table(count, &Cancellation::default()).unwrap();
            assert_eq!(states.len(), count);
            assert!(
                states
                    .iter()
                    .all(|state| state.stack.is_none() && !state.queued)
            );
        }
    }

    #[test]
    fn rejects_original_invalid_stack_paths_and_jump() {
        rejects(vec![Op::Pop, Op::Return]);
        rejects(vec![Op::Jump(999)]);
        rejects(vec![Op::Constant(Datum::Boolean(true))]);
        rejects(vec![
            Op::Constant(Datum::Boolean(true)),
            Op::Constant(Datum::Boolean(true)),
            Op::Return,
        ]);
        rejects(vec![
            Op::Constant(Datum::Boolean(true)),
            Op::JumpFalse(3),
            Op::Constant(Datum::Boolean(true)),
            Op::Jump(3),
        ]);
    }
    #[test]
    fn missing_source_metadata_on_an_unterminated_constant_is_a_structured_error() {
        let function = Function {
            code: vec![Op::Constant(Datum::Boolean(true))].into(),
            locations: vec![None],
            ..Default::default()
        };
        let error = verify(&[function], &Cancellation::default(), None).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Verify);
        assert!(error.span.is_none());
    }
    #[test]
    fn checks_unreachable_function_operands_and_every_stack_effect() {
        rejects(vec![Op::Closure(999), Op::Return]);
        rejects(vec![
            Op::Constant(Datum::Boolean(true)),
            Op::Return,
            Op::Jump(999),
        ]);
        for op in [
            Op::Dup,
            Op::Swap,
            Op::CaseLambda(3),
            Op::Call(1, false),
            Op::Call(1, true),
            Op::Set("x".into()),
        ] {
            rejects(vec![op, Op::Return]);
        }
        rejects(vec![Op::Call(usize::MAX, false)]);
    }
    fn function(code: Vec<Op>) -> Function {
        Function {
            code: code.into(),
            ..Default::default()
        }
    }
    fn child() -> Function {
        function(vec![Op::Constant(Datum::Boolean(true)), Op::Return])
    }
    #[test]
    fn rejects_scalars_dynamic_bundles_and_case_procedures_as_clauses() {
        rejects(vec![
            Op::Constant(Datum::Boolean(true)),
            Op::CaseLambda(1),
            Op::Return,
        ]);
        rejects(vec![
            Op::Load("f".into()),
            Op::Call(0, false),
            Op::CaseLambda(1),
            Op::Return,
        ]);
        rejects(vec![Op::CaseLambda(0), Op::CaseLambda(1), Op::Return]);
    }
    #[test]
    fn closure_types_survive_dup_swap_and_branch_merges() {
        let mut functions = vec![
            function(vec![
                Op::Constant(Datum::Boolean(true)),
                Op::JumpFalse(4),
                Op::Closure(1),
                Op::Jump(5),
                Op::Closure(2),
                Op::Dup,
                Op::Swap,
                Op::CaseLambda(2),
                Op::Return,
            ]),
            child(),
            child(),
        ];
        verify(&functions, &Cancellation::default(), None).unwrap();
        functions[0].code.as_mut_slice()[4] = Op::Constant(Datum::Boolean(true));
        assert_eq!(
            verify(&functions, &Cancellation::default(), None)
                .unwrap_err()
                .kind,
            ErrorKind::Verify
        );
    }
    #[test]
    fn a_widening_backedge_requeues_an_already_checked_join() {
        let functions = [
            function(vec![
                Op::Closure(1),
                Op::Jump(2),
                Op::Dup,
                Op::CaseLambda(1),
                Op::Pop,
                Op::Pop,
                Op::Constant(Datum::Boolean(true)),
                Op::Jump(2),
            ]),
            child(),
        ];
        assert_eq!(
            verify(&functions, &Cancellation::default(), None)
                .unwrap_err()
                .kind,
            ErrorKind::Verify
        );
    }
    #[test]
    fn long_persistent_stacks_have_linear_allocation_and_respect_small_budgets() {
        let mut code = vec![Op::Constant(Datum::Boolean(true)); 20_000];
        code.extend((1..20_000).map(|_| Op::Pop));
        code.push(Op::Return);
        let functions = [function(code)];
        let budget = ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 4 << 20,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        verify(&functions, &Cancellation::default(), Some(&budget)).unwrap();
        assert!(budget.usage().allocation_bytes < 4 << 20);
        let small = ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 1024,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            verify(&functions, &Cancellation::default(), Some(&small))
                .unwrap_err()
                .kind,
            ErrorKind::Resource
        );
        assert!(small.usage().allocation_bytes <= 1024);
    }
    #[test]
    fn flow_storage_is_reserved_before_allocating_and_cancel_precedes_the_budget() {
        let mut code = Vec::new();
        for _ in 0..100 {
            code.extend([Op::Constant(Datum::Boolean(true)), Op::Pop]);
        }
        code.extend([Op::Constant(Datum::Boolean(true)), Op::Return]);
        let budget = ResourceBudget::new(crate::ResourceLimits {
            allocation_bytes: 512,
            source_bytes: 0,
            snapshot_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        let functions = [function(code)];
        let error = verify(&functions, &Cancellation::default(), Some(&budget)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains("Allocation"));
        let cancellation = Cancellation::default();
        cancellation.cancel();
        assert_eq!(
            verify(&functions, &cancellation, Some(&budget))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
    }
    #[test]
    fn rejects_unbalanced_tail_calls_excessive_counts_and_stack_heights() {
        rejects(vec![
            Op::Constant(Datum::Boolean(true)),
            Op::Load("f".into()),
            Op::Call(0, true),
        ]);
        rejects(vec![Op::CaseLambda(65537), Op::Return]);
        rejects(vec![Op::Call(65537, false), Op::Return]);
        let mut code = vec![Op::Constant(Datum::Boolean(true)); 65537];
        code.push(Op::Return);
        rejects(code);
    }
}
