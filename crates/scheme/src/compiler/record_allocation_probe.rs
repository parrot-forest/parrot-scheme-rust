//! 真实分配拒绝测试直接使用生产 Realm，不在分配前插入模拟返回。
use super::{Expansion, Realm};
use crate::Result;
use alloc::string::String;

pub struct RealmRecordProbe {
    expansion: Expansion,
    realm: Realm,
}

impl RealmRecordProbe {
    pub fn try_new() -> Result<Self> {
        let expansion = Expansion::with_token(crate::Cancellation::try_new()?);
        Ok(Self {
            expansion,
            realm: Realm::try_default()?,
        })
    }

    pub fn fork(&self) -> Self {
        Self {
            expansion: Expansion::with_token(self.expansion.cancellation.clone()),
            realm: self.realm.clone(),
        }
    }

    pub fn export(&mut self, name: &str, record: &(String, String)) -> Result<()> {
        self.realm.export_record(name, record, &self.expansion)
    }

    pub fn get(&self, name: &str) -> Option<&(String, String)> {
        self.realm.records.get(name)
    }
}
