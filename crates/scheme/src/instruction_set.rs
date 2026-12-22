//! 进程内指令的只读合同。版本只标识诊断格式，不承诺可导入的字节码 ABI。

/// 指令合同格式版本。
pub const INSTRUCTION_SET_VERSION: u32 = 1;

/// 指令的操作数、栈效果、控制转移及运行时边界。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstructionEntry {
    pub opcode: &'static str,
    pub operand: &'static str,
    pub input: &'static str,
    pub output: &'static str,
    pub control: &'static str,
    pub runtime_checks: &'static str,
    pub capability: &'static str,
}

macro_rules! contracts {
    ($( $name:ident => ($operand:literal, $input:literal, $output:literal, $control:literal, $checks:literal, $capability:literal) ),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Opcode { $( $name ),+ }
        impl Opcode {
            pub(crate) fn entry(self) -> &'static InstructionEntry {
                match self { $( Self::$name => &InstructionEntry {
                    opcode: stringify!($name), operand: $operand, input: $input, output: $output,
                    control: $control, runtime_checks: $checks, capability: $capability,
                } ),+ }
            }
        }
        /// 返回不可变、完整且按声明排序的指令合同。
        pub fn instruction_set() -> &'static [InstructionEntry] {
            const ENTRIES: &[InstructionEntry] = &[$(InstructionEntry {
                opcode: stringify!($name), operand: $operand, input: $input, output: $output,
                control: $control, runtime_checks: $checks, capability: $capability,
            }),+];
            ENTRIES
        }
    };
}

contracts! {
    NativeHost => ("native-id", "S", "S single", "next", "registered", "native-host"),
    Constant => ("Datum", "S", "S single", "next", "none", "none"),
    SyntaxPlan => ("syntax-plan", "S", "S single", "next", "syntax-context", "none"),
    Builtin => ("builtin-name", "S", "S single", "next", "registered", "none"),
    InvokeLibrary => ("library-id,function?", "S", "S", "invoke-return", "initialized-once", "library-loader"),
    Load => ("binding", "S", "S single", "next", "bound,initialized", "none"),
    Standard => ("standard-binding", "S", "S single", "next", "bound,initialized", "none"),
    Declare => ("binding", "S", "S", "next", "declaration-identity", "none"),
    Define => ("binding", "S bundle", "S single", "next", "single", "none"),
    Initialize => ("binding", "S bundle", "S single", "next", "single,uninitialized,initializer-once", "none"),
    Set => ("binding", "S bundle", "S single", "next", "single,bound,initialized,writable", "none"),
    Pop => ("none", "S bundle", "S", "next", "none", "none"),
    Dup => ("none", "S a", "S a a", "next", "none", "none"),
    Swap => ("none", "S a b", "S b a", "next", "none", "none"),
    CaseLambda => ("count", "S closure*n", "S procedure", "next", "none", "none"),
    CaseMatch => ("patterns", "S bundle", "S single", "next", "single,syntax-pattern", "none"),
    BindValues => ("function-id,groups", "S bundle*n", "S bundle", "call-return", "value-count", "none"),
    TailBindValues => ("function-id,groups", "bundle*n", "delivered bundle", "tail-transfer", "value-count", "none"),
    Jump => ("pc", "S", "S", "target", "none", "none"),
    JumpFalse => ("pc", "S bundle", "S", "next|target", "single", "none"),
    Closure => ("function-id", "S", "S closure", "next", "none", "none"),
    Call => ("count", "S bundle*(n+1)", "S bundle", "call-return", "single,procedure,arity", "dynamic-target-at-host-boundary"),
    TailCall => ("count", "bundle*(n+1)", "delivered bundle", "tail-transfer", "single,procedure,arity", "dynamic-target-at-host-boundary"),
    Return => ("none", "bundle", "delivered bundle", "return-target", "none", "none"),
}

impl crate::compiler::Op {
    pub(crate) fn descriptor(&self) -> &'static InstructionEntry {
        let opcode = match self {
            Self::NativeHost(_) => Opcode::NativeHost,
            Self::Constant(_) => Opcode::Constant,
            Self::SyntaxPlan(_) => Opcode::SyntaxPlan,
            Self::Builtin(_) => Opcode::Builtin,
            Self::InvokeLibrary { .. } => Opcode::InvokeLibrary,
            Self::Load(_) | Self::LoadLocal(_, _) => Opcode::Load,
            Self::Standard(_) => Opcode::Standard,
            Self::Declare(_) => Opcode::Declare,
            Self::Define(_) => Opcode::Define,
            Self::Initialize(_) => Opcode::Initialize,
            Self::Set(_) | Self::SetLocal(_, _) => Opcode::Set,
            Self::Pop => Opcode::Pop,
            Self::Dup => Opcode::Dup,
            Self::Swap => Opcode::Swap,
            Self::CaseLambda(_) => Opcode::CaseLambda,
            Self::CaseMatch(_) => Opcode::CaseMatch,
            Self::BindValues { tail: false, .. } => Opcode::BindValues,
            Self::BindValues { tail: true, .. } => Opcode::TailBindValues,
            Self::Jump(_) => Opcode::Jump,
            Self::JumpFalse(_) => Opcode::JumpFalse,
            Self::Closure(_) => Opcode::Closure,
            Self::Call(_, false) => Opcode::Call,
            Self::Call(_, true) => Opcode::TailCall,
            Self::Return => Opcode::Return,
        };
        opcode.entry()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Datum, compiler::Op};
    use alloc::{collections::BTreeSet, vec};

    #[test]
    fn immutable_contract_covers_each_actual_opcode_once() {
        let representatives = vec![
            Op::NativeHost(0),
            Op::Constant(Datum::Boolean(true)),
            Op::SyntaxPlan(alloc::boxed::Box::new(crate::syntax::Plan::Pattern {
                pattern: crate::syntax::Pattern::Any,
                variables: vec![],
            })),
            Op::Builtin("+"),
            Op::InvokeLibrary {
                library: 0,
                function: None,
            },
            Op::Load("x".into()),
            Op::Standard("+".into()),
            Op::Declare("x".into()),
            Op::Define("x".into()),
            Op::Initialize("x".into()),
            Op::Set("x".into()),
            Op::Pop,
            Op::Dup,
            Op::Swap,
            Op::CaseLambda(0),
            Op::CaseMatch(vec![]),
            Op::BindValues {
                function: 0,
                groups: vec![].into(),
                tail: false,
            },
            Op::BindValues {
                function: 0,
                groups: vec![].into(),
                tail: true,
            },
            Op::Jump(0),
            Op::JumpFalse(0),
            Op::Closure(0),
            Op::Call(0, false),
            Op::Call(0, true),
            Op::Return,
        ];
        let actual: alloc::vec::Vec<_> = representatives
            .iter()
            .map(Op::descriptor)
            .copied()
            .collect();
        assert_eq!(actual, instruction_set());
        assert_eq!(
            actual
                .iter()
                .map(|entry| entry.opcode)
                .collect::<BTreeSet<_>>()
                .len(),
            actual.len()
        );
        assert!(
            actual
                .iter()
                .all(|e| !e.runtime_checks.is_empty() && !e.capability.is_empty())
        );
        assert!(core::ptr::eq(instruction_set(), instruction_set()));
    }
}
