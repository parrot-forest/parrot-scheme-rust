use alloc::{borrow::Cow, boxed::Box, string::String, sync::Arc};
use core::{
    borrow::Borrow,
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    ops::Deref,
};

/// 不可变来源名称；语法位置和诊断复制共享内容，不重复申请名称存储。
#[derive(Clone)]
pub struct SourceName(NameStorage);

#[derive(Clone)]
enum NameStorage {
    Static(&'static str),
    Shared(Arc<str>),
    Diagnostic(triomphe::Arc<String>),
}

pub(crate) fn copy_name_text(text: &str) -> crate::Result<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len())
        .map_err(|_| crate::Error::allocation_failed("Cannot retain source name"))?;
    copy.push_str(text);
    Ok(copy)
}

impl SourceName {
    /// 静态来源名不申请堆空间；用于虚拟机自身的诊断名称。
    pub const fn from_static(text: &'static str) -> Self {
        Self(NameStorage::Static(text))
    }

    pub(crate) fn try_copy(text: &str) -> Option<Self> {
        Self::try_from_owned(copy_name_text(text).ok()?)
    }
    pub(crate) fn try_from_owned(text: String) -> Option<Self> {
        triomphe::Arc::try_new(text)
            .ok()
            .map(|arc| Self(NameStorage::Diagnostic(arc)))
    }
    pub fn as_str(&self) -> &str {
        match &self.0 {
            NameStorage::Static(text) => text,
            NameStorage::Shared(text) => text,
            NameStorage::Diagnostic(text) => text.as_str(),
        }
    }
}
impl PartialEq for SourceName {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for SourceName {}
impl Ord for SourceName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}
impl PartialOrd for SourceName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Hash for SourceName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}
impl Deref for SourceName {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl AsRef<str> for SourceName {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}
impl Borrow<str> for SourceName {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl fmt::Display for SourceName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), formatter)
    }
}
impl fmt::Debug for SourceName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}
impl From<String> for SourceName {
    fn from(value: String) -> Self {
        Self(NameStorage::Shared(Arc::from(value)))
    }
}
impl From<&str> for SourceName {
    fn from(value: &str) -> Self {
        Self(NameStorage::Shared(Arc::from(value)))
    }
}
impl From<&String> for SourceName {
    fn from(value: &String) -> Self {
        Self::from(value.as_str())
    }
}
impl From<Arc<str>> for SourceName {
    fn from(value: Arc<str>) -> Self {
        Self(NameStorage::Shared(value))
    }
}
impl From<Box<str>> for SourceName {
    fn from(value: Box<str>) -> Self {
        Self(NameStorage::Shared(Arc::from(value)))
    }
}
impl From<Cow<'_, str>> for SourceName {
    fn from(value: Cow<'_, str>) -> Self {
        Self::from(value.into_owned())
    }
}
impl From<&SourceName> for SourceName {
    fn from(value: &SourceName) -> Self {
        value.clone()
    }
}
impl From<SourceName> for String {
    fn from(value: SourceName) -> Self {
        String::from(value.as_str())
    }
}
impl From<&SourceName> for String {
    fn from(value: &SourceName) -> Self {
        String::from(value.as_str())
    }
}
impl PartialEq<str> for SourceName {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}
impl PartialEq<&str> for SourceName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
impl PartialEq<String> for SourceName {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}
impl PartialEq<SourceName> for String {
    fn eq(&self, other: &SourceName) -> bool {
        self.as_str() == other.as_str()
    }
}
impl PartialEq<SourceName> for str {
    fn eq(&self, other: &SourceName) -> bool {
        self == other.as_str()
    }
}
impl PartialEq<SourceName> for &str {
    fn eq(&self, other: &SourceName) -> bool {
        *self == other.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, format};

    #[test]
    fn clones_share_immutable_storage_and_keep_text_traits() {
        let name = SourceName::from("source.ss");
        let copied = name.clone();
        assert!(core::ptr::eq(name.as_str(), copied.as_str()));
        let diagnostic = SourceName::try_copy("source.ss").unwrap();
        assert_eq!(diagnostic, copied);
        assert_eq!(diagnostic.cmp(&copied), Ordering::Equal);
        assert!(core::ptr::eq(
            diagnostic.as_str(),
            diagnostic.clone().as_str()
        ));
        assert_eq!(name, "source.ss");
        assert_eq!(name, String::from("source.ss"));
        assert_eq!(format!("{name}"), "source.ss");
        assert_eq!(format!("{name:?}"), "\"source.ss\"");
        assert_eq!(BTreeMap::from([(copied, 42)]).get("source.ss"), Some(&42));
        assert_eq!(String::from(name), "source.ss");
    }
}
