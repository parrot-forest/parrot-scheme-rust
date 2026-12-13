use crate::{
    Error, ErrorKind, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::Vm,
};
use alloc::{string::String, vec::Vec};

pub(crate) const NAMES: &[&str] = &["command-line"];

pub(crate) fn copy_argument(text: &str) -> Result<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len())
        .map_err(|_| Error::allocation_failed("Program argument storage unavailable"))?;
    copy.push_str(text);
    Ok(copy)
}

pub(crate) fn named_arguments(name: &str) -> Result<Vec<String>> {
    let mut arguments = Vec::new();
    arguments
        .try_reserve_exact(1)
        .map_err(|_| Error::allocation_failed("Program argument storage unavailable"))?;
    arguments.push(copy_argument(name)?);
    Ok(arguments)
}

pub(crate) fn validate(arguments: &[String]) -> Result<()> {
    if arguments.is_empty()
        || arguments.len() > 4096
        || arguments
            .iter()
            .map(String::len)
            .try_fold(0usize, usize::checked_add)
            .is_none_or(|size| size > 1_048_576)
    {
        return Err(Error::try_message(
            ErrorKind::Range,
            "Invalid program argument context",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, arguments: Vec<Value>) -> Result<Action> {
    call_retained(vm, &arguments)
}

pub(crate) fn call_retained(vm: &mut Vm, arguments: &[Value]) -> Result<Action> {
    if !arguments.is_empty() {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "command-line takes no arguments",
        ));
    }
    let mut work = CommandLine::new(vm.command_line.len());
    loop {
        if let Some(value) = work.advance(vm)? {
            return Action::return_values([value]);
        }
        if vm.is_running() {
            return Ok(Action::Work(crate::native_work::PendingWork::CommandLine(
                work,
            )));
        }
    }
}

/// 从最后一个参数向前构造新列表。分片期间宿主不能更换正在运行的 VM 的参数。
pub(crate) struct CommandLine {
    remaining: usize,
    tail: Value,
    offset: usize,
    scalar_count: usize,
    chars: Option<Vec<char>>,
}

impl CommandLine {
    fn new(remaining: usize) -> Self {
        Self {
            remaining,
            tail: Value::Nil,
            offset: 0,
            scalar_count: 0,
            chars: None,
        }
    }

    pub(crate) fn roots(&self, sink: &mut impl crate::gc_work::TraceSink<Value>) {
        sink.push(self.tail.clone());
    }

    pub(crate) fn advance(&mut self, vm: &mut Vm) -> Result<Option<Value>> {
        // 先分片计数再一次预留准确容量，避免长 Unicode 参数复制时反复迁移缓冲区。
        vm.charge_work(0)?;
        let mut steps = 128;
        while self.remaining > 0 && steps > 0 {
            let argument = &vm.command_line[self.remaining - 1];
            for ch in argument[self.offset..].chars().take(steps) {
                if let Some(chars) = &mut self.chars {
                    chars.push(ch);
                } else {
                    self.scalar_count += 1;
                }
                self.offset += ch.len_utf8();
                steps -= 1;
            }
            if self.offset < argument.len() {
                return Ok(None);
            }
            self.offset = 0;
            if let Some(chars) = self.chars.take() {
                vm.charge_work(1)?;
                let string = vm.heap.alloc(Object::String(chars, true))?;
                self.tail = vm
                    .heap
                    .alloc(Object::Pair(string, self.tail.clone(), true))?;
                self.remaining -= 1;
                self.scalar_count = 0;
                // 空参数也消耗一个循环步。
                steps = steps.saturating_sub(1);
            } else {
                vm.check_allocation(self.scalar_count, core::mem::size_of::<char>())?;
                let mut chars = Vec::new();
                chars.try_reserve_exact(self.scalar_count).map_err(|_| {
                    Error::allocation_failed("Command-line string storage unavailable")
                })?;
                self.chars = Some(chars);
            }
        }
        Ok((self.remaining == 0).then(|| self.tail.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunState;
    use alloc::vec;

    #[test]
    fn program_argument_limit_counts_total_utf8_bytes() {
        let half = "😀".repeat(131_072);
        let mut vm = Vm::default();
        let exact = vec![half.clone(), half];
        vm.set_command_line(exact.clone()).unwrap();
        let mut oversized = exact.clone();
        oversized.push("x".into());
        assert_eq!(
            vm.set_command_line(oversized).unwrap_err().kind,
            ErrorKind::Range
        );
        assert_eq!(vm.command_line, exact);
    }

    #[test]
    fn command_line_copies_unicode_and_empty_arguments_across_gc_slices() {
        for (args, expected) in [
            (
                vec!["🦜λ".repeat(400), String::new(), "fin".into()],
                "(800 3 0)",
            ),
            (vec![String::new(); 512], "(0 512 0)"),
        ] {
            let mut vm = Vm::default();
            vm.set_command_line(args).unwrap();
            vm.start("(let ((a (command-line))) (list (string-length (car a)) (length a) (string-length (cadr a))))").unwrap();
            let mut slices = 0;
            loop {
                if matches!(
                    vm.native_work,
                    Some(crate::native_work::PendingWork::CommandLine(_))
                ) {
                    slices += 1;
                    vm.try_collect_garbage().unwrap();
                    assert_eq!(
                        vm.set_command_line(vec!["replacement".into()])
                            .unwrap_err()
                            .kind,
                        ErrorKind::State
                    );
                }
                if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                    assert_eq!(result.values, [expected]);
                    break;
                }
            }
            assert!(slices >= 3);
        }
    }

    #[test]
    fn cancelling_a_partial_command_line_leaves_the_vm_and_arguments_usable() {
        let mut vm = Vm::default();
        vm.set_command_line(vec!["δ".repeat(512), "saved".into()])
            .unwrap();
        vm.start("(command-line)").unwrap();
        while !matches!(
            vm.native_work,
            Some(crate::native_work::PendingWork::CommandLine(_))
        ) {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(string-length (car (command-line)))")
                .unwrap()
                .values,
            ["512"]
        );
    }
}
