use crate::{Error, ErrorKind, NativeContext, Result, Root, Vm, heap::Object};
use alloc::boxed::Box;
use core::{any::Any, fmt, marker::PhantomData};
use fallible_collections::FallibleBox;

pub struct HostType<T: Send + Sync + 'static> {
    pub(crate) identity: triomphe::Arc<str>,
    payload: PhantomData<fn() -> T>,
}
impl<T: Send + Sync + 'static> Clone for HostType<T> {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity.clone(),
            payload: PhantomData,
        }
    }
}
impl<T: Send + Sync + 'static> HostType<T> {
    pub fn new(name: &str) -> Result<Self> {
        if name.is_empty()
            || name.len() > 64
            || !name.as_bytes()[0].is_ascii_lowercase()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid host reference type name",
            ));
        }
        Ok(Self {
            identity: triomphe::Arc::try_from_header_and_str((), name)
                .map_err(|_| {
                    Error::allocation_failed("Host reference type token allocation failed")
                })?
                .into(),
            payload: PhantomData,
        })
    }
    /// 将宿主载荷装入类型化引用。
    ///
    /// 宿主引用的两个堆对象（载荷和外层引用）都使用可失败分配。这样在
    /// 低内存或分配器拒绝时，调用方能收到 `Resource`，而不是在公开宿主
    /// API 中因 `Arc::new` 终止进程。
    pub fn wrap(&self, payload: T) -> Result<HostReference> {
        let payload: Box<dyn Any + Send + Sync> = <Box<T> as FallibleBox<T>>::try_new(payload)
            .map_err(|_| Error::allocation_failed("Host reference payload allocation failed"))?;
        let payload = triomphe::Arc::try_new(payload)
            .map_err(|_| Error::allocation_failed("Host reference payload allocation failed"))?;
        triomphe::Arc::try_new(Reference {
            identity: self.identity.clone(),
            payload,
        })
        .map(HostReference)
        .map_err(|_| Error::allocation_failed("Host reference allocation failed"))
    }
    pub fn accepts(&self, value: &HostReference) -> bool {
        triomphe::Arc::ptr_eq(&self.identity, &value.0.identity)
    }
    pub fn unwrap<'a>(&self, value: &'a HostReference) -> Result<&'a T> {
        if !self.accepts(value) {
            return Err(Error::try_message(
                ErrorKind::Type,
                "Wrong host reference type token",
            ));
        }
        value
            .0
            .payload
            .as_ref()
            .as_ref()
            .downcast_ref()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "Invalid host payload"))
    }
}
struct Reference {
    identity: triomphe::Arc<str>,
    payload: triomphe::Arc<Box<dyn Any + Send + Sync>>,
}
#[derive(Clone)]
pub struct HostReference(triomphe::Arc<Reference>);
impl HostReference {
    pub(crate) fn has_type(&self, token: &triomphe::Arc<str>) -> bool {
        triomphe::Arc::ptr_eq(token, &self.0.identity)
    }
    pub fn type_name(&self) -> &str {
        &self.0.identity
    }
    pub(crate) fn identity(&self) -> usize {
        triomphe::Arc::as_ptr(&self.0) as usize
    }
}
impl PartialEq for HostReference {
    fn eq(&self, other: &Self) -> bool {
        triomphe::Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for HostReference {}
impl fmt::Debug for HostReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#<host:{}>", self.type_name())
    }
}
impl Vm {
    pub fn import_reference(&mut self, reference: HostReference) -> Result<Root> {
        // Reserve the external root before publishing or charging its object.
        self.roots.reserve(1)?;
        let value = self.heap.alloc(Object::HostReference(reference))?;
        self.roots.keep(value)
    }
    pub fn export_reference(&self, value: &Root) -> Result<HostReference> {
        match self.heap.get(&self.roots.get(value)?)? {
            Object::HostReference(reference) => Ok(reference.clone()),
            _ => Err(Error::try_message(
                ErrorKind::Type,
                "Expected host reference",
            )),
        }
    }
}
impl NativeContext<'_> {
    pub fn import_reference(&mut self, reference: HostReference) -> Result<Root> {
        self.vm.import_reference(reference)
    }
    pub fn export_reference(&self, value: &Root) -> Result<HostReference> {
        self.vm.export_reference(value)
    }
}
