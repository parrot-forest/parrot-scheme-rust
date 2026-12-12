//! 可供宿主注册表使用的不可变签名和同步调用边界。
//!
//! 下列 JVM 反例在 Rust 的注册或调用入口由类型系统拒绝。
//!
//! ```compile_fail,E0308
//! use parrot_scheme_rust::{Vm, host_contract::Schema};
//! fn null_value(schema: &Schema, vm: &Vm) { schema.accepts(vm, None); }
//! ```
//! ```compile_fail,E0600
//! use parrot_scheme_rust::host_contract::{Kind, Schema};
//! let _ = Schema::new(Kind::Any, -1);
//! ```
//! ```compile_fail,E0596
//! use parrot_scheme_rust::host_contract::HostFunctionSpec;
//! fn change(spec: &HostFunctionSpec) { spec.declaration().arguments.clear(); }
//! ```
//! ```compile_fail,E0600
//! use parrot_scheme_rust::host_contract::Declaration;
//! fn negative_cost(d: &mut Declaration) { d.cost_units = -1; }
//! ```
//! ```compile_fail,E0600
//! let _ = core::time::Duration::from_nanos(-1);
//! ```
use crate::heap::{Object, Value};
use crate::{
    Error, ErrorKind, HostType, NativeContext, NativeFunction, Number, Result, Root, ValueKind, Vm,
};
use alloc::{string::String, vec::Vec};
use core::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    Pure,
    DeviceRead,
    UiRead,
    UiWrite,
    StorageRead,
    StorageWrite,
    Network,
    Events,
    Log,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreadPolicy {
    Owner,
    OwnerNonMain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Any,
    Boolean,
    ExactInteger,
    String,
    Symbol,
    Bytevector,
    Vector,
    Procedure,
}

#[derive(Clone)]
enum Check {
    Value(Kind, usize),
    Reference(triomphe::Arc<str>),
}

#[derive(Clone)]
pub struct Schema(Check);

/// 可对外公开的值约束。宿主引用只公开名称，类型令牌由注册方持有。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchemaDescription<'a> {
    Value(Kind, usize),
    HostReference(&'a str),
}

impl Schema {
    pub fn description(&self) -> SchemaDescription<'_> {
        match &self.0 {
            Check::Value(kind, limit) => SchemaDescription::Value(*kind, *limit),
            Check::Reference(identity) => SchemaDescription::HostReference(identity),
        }
    }

    pub fn new(kind: Kind, limit: usize) -> Result<Self> {
        if limit > 1_048_576 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid host value limit",
            ));
        }
        Ok(Self(Check::Value(kind, limit)))
    }

    pub fn reference<T: Send + Sync + 'static>(token: &HostType<T>) -> Self {
        Self(Check::Reference(token.identity.clone()))
    }

    pub fn accepts(&self, vm: &Vm, root: &Root) -> Result<bool> {
        self.accepts_value(vm, &vm.roots.get(root)?)
    }

    fn text_fits(text: &str, limit: usize) -> bool {
        text.len() <= limit.saturating_mul(4) && text.chars().take(limit + 1).count() <= limit
    }

    fn integer_fits(number: &Number, limit: usize) -> bool {
        let Number::Exact(n) = number else {
            return false;
        };
        if !n.is_integer() {
            return false;
        }
        let value = n.numer();
        let bits = value.bits();
        let negative_power_of_two = value.sign() == num_bigint::Sign::Minus
            && value.trailing_zeros() == bits.checked_sub(1);
        bits - u64::from(negative_power_of_two) <= limit as u64
    }

    #[cfg(feature = "std")]
    pub(crate) fn accepts_datum(&self, datum: &crate::Datum) -> bool {
        use crate::Datum;
        let Check::Value(kind, limit) = &self.0 else {
            return false;
        };
        match (kind, datum) {
            (Kind::Any, _) | (Kind::Boolean, Datum::Boolean(_)) => true,
            (Kind::ExactInteger, Datum::Number(number)) => Self::integer_fits(number, *limit),
            (Kind::String, Datum::String(name)) | (Kind::Symbol, Datum::Symbol(name)) => {
                Self::text_fits(name, *limit)
            }
            (Kind::Bytevector, Datum::Bytevector(bytes)) => bytes.len() <= *limit,
            (Kind::Vector, Datum::Vector(items)) => items.len() <= *limit,
            _ => false,
        }
    }

    pub(crate) fn accepts_value(&self, vm: &Vm, value: &Value) -> Result<bool> {
        let (kind, limit) = match &self.0 {
            Check::Value(kind, limit) => (*kind, *limit),
            Check::Reference(token) => {
                if !matches!(value, Value::Object(_)) {
                    return Ok(false);
                }
                return Ok(
                    matches!(vm.heap.get(value)?, Object::HostReference(reference) if reference.has_type(token)),
                );
            }
        };
        Ok(match kind {
            Kind::Any => true,
            Kind::Boolean => matches!(value, Value::Boolean(_)),
            Kind::Symbol => matches!(value, Value::Symbol(name) if Self::text_fits(name,limit)),
            Kind::Procedure => vm.kind_of_value(value)? == ValueKind::Procedure,
            _ if !matches!(value, Value::Object(_)) => false,
            _ => match (kind, vm.heap.get(value)?) {
                (Kind::ExactInteger, Object::Number(number)) => Self::integer_fits(number, limit),
                (Kind::String, Object::String(chars, _)) => chars.len() <= limit,
                (Kind::Vector, Object::Vector(items, _)) => items.len() <= limit,
                (Kind::Bytevector, Object::Bytevector(bytes, _)) => bytes.len() <= limit,
                _ => false,
            },
        })
    }
}

/// 注册时一次性转移所有权。调用者只能通过共享借用读取已验证的声明。
pub struct Declaration {
    pub capability: String,
    pub effect: Effect,
    pub thread: ThreadPolicy,
    pub minimum_arguments: usize,
    pub arguments: Vec<Schema>,
    pub results: Vec<Schema>,
    pub cost_units: u64,
    pub maximum_wait: Duration,
}

pub struct HostFunctionSpec(Declaration);

pub(crate) fn valid_capability(name: &str) -> bool {
    name.len() <= 128
        && name.split('.').all(|part| {
            let mut bytes = part.bytes();
            bytes.next().is_some_and(|c| c.is_ascii_lowercase())
                && bytes.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

impl HostFunctionSpec {
    pub fn new(spec: Declaration) -> Result<Self> {
        if !valid_capability(&spec.capability)
            || (spec.effect != Effect::Pure && spec.thread != ThreadPolicy::OwnerNonMain)
            || spec.minimum_arguments > spec.arguments.len()
            || spec.arguments.len() > 4096
            || spec.results.len() > 4096
            || !(1..=1_048_576).contains(&spec.cost_units)
            || spec.maximum_wait > Duration::from_secs(86_400)
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid host function declaration",
            ));
        }
        Ok(Self(spec))
    }

    pub fn declaration(&self) -> &Declaration {
        &self.0
    }

    fn matches(vm: &Vm, schemas: &[Schema], values: &[Root]) -> Result<bool> {
        for (schema, value) in schemas.iter().zip(values) {
            if !schema.accepts(vm, value)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn accepts_arguments(&self, vm: &Vm, values: &[Root]) -> Result<bool> {
        Ok(
            (self.0.minimum_arguments..=self.0.arguments.len()).contains(&values.len())
                && Self::matches(vm, &self.0.arguments, values)?,
        )
    }

    pub fn accepts_results(&self, vm: &Vm, values: &[Root]) -> Result<bool> {
        Ok(values.len() == self.0.results.len() && Self::matches(vm, &self.0.results, values)?)
    }

    /// 建立受签名检查的同步函数。宿主在 admit 中检查当次授权、执行线程及剩余额度。
    pub fn synchronous<A, F>(self, admit: A, body: F) -> Result<NativeFunction>
    where
        A: Fn(&Declaration, &NativeContext<'_>) -> Result<()> + Send + Sync + 'static,
        F: Fn(&mut NativeContext<'_>, &[Root]) -> Result<Vec<Root>> + Send + Sync + 'static,
    {
        let spec = triomphe::Arc::try_new(self).map_err(|_| {
            Error::allocation_failed("Host function specification allocation failed")
        })?;
        let checked = spec.clone();
        let mut function = NativeFunction::new(
            spec.0.minimum_arguments,
            spec.0.arguments.len(),
            move |context, args| {
                admit(checked.declaration(), context)?;
                body(context, args)
            },
        )?;
        function.declaration = Some(spec);
        Ok(function)
    }

    /// 签名约束覆盖立即返回和异步完成。回调线程可发布数据，VM 所有者检查句柄与返回类型。
    #[cfg(feature = "std")]
    pub fn asynchronous<A, F>(self, admit: A, body: F) -> Result<NativeFunction>
    where
        A: Fn(&Declaration, &NativeContext<'_>) -> Result<()> + Send + Sync + 'static,
        F: Fn(&mut NativeContext<'_>, &[Root]) -> Result<crate::HostOutcome>
            + Send
            + Sync
            + 'static,
    {
        let spec = triomphe::Arc::try_new(self).map_err(|_| {
            Error::allocation_failed("Host function specification allocation failed")
        })?;
        let checked = spec.clone();
        let mut function = NativeFunction::asynchronous(
            spec.0.minimum_arguments,
            spec.0.arguments.len(),
            move |context, args| {
                admit(checked.declaration(), context)?;
                body(context, args)
            },
        )?;
        function.declaration = Some(spec);
        Ok(function)
    }
}

#[cfg(all(test, feature = "std"))]
mod async_tests;
#[cfg(test)]
mod tests;
