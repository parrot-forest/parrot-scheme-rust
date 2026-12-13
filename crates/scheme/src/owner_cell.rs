//! 可失败发布的单 owner 共享状态。
//!
//! triomphe 的控制块把强、弱句柄的存储一起保留；`owners` 单独记录可访问
//! 载荷的句柄数。最后一个 owner 先取出并释放载荷，弱句柄不能延长载荷寿命。
//! Cell/RefCell 保持线程约束，整个实现不依赖标准 Rc 的私有布局或 unsafe。
use core::cell::{BorrowError, BorrowMutError, Cell, Ref, RefCell, RefMut};
use triomphe::Arc;

struct State<T> {
    owners: Cell<usize>,
    value: RefCell<Option<T>>,
}

pub(crate) struct Shared<T>(Arc<State<T>>);
pub(crate) struct Weak<T>(Arc<State<T>>);

impl<T> Shared<T> {
    pub(crate) fn try_new(value: T, message: &'static str) -> crate::Result<Self> {
        Arc::try_new(State {
            owners: Cell::new(1),
            value: RefCell::new(Some(value)),
        })
        .map(Self)
        .map_err(|_| crate::Error::allocation_failed(message))
    }

    pub(crate) fn downgrade(this: &Self) -> Weak<T> {
        Weak(this.0.clone())
    }

    pub(crate) fn borrow(&self) -> Ref<'_, T> {
        Ref::map(self.0.value.borrow(), |value| {
            value.as_ref().expect("live owner retains its value")
        })
    }

    pub(crate) fn borrow_mut(&self) -> RefMut<'_, T> {
        RefMut::map(self.0.value.borrow_mut(), |value| {
            value.as_mut().expect("live owner retains its value")
        })
    }

    pub(crate) fn try_borrow(&self) -> Result<Ref<'_, T>, BorrowError> {
        self.0.value.try_borrow().map(|value| {
            Ref::map(value, |value| {
                value.as_ref().expect("live owner retains its value")
            })
        })
    }

    pub(crate) fn try_borrow_mut(&self) -> Result<RefMut<'_, T>, BorrowMutError> {
        self.0.value.try_borrow_mut().map(|value| {
            RefMut::map(value, |value| {
                value.as_mut().expect("live owner retains its value")
            })
        })
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        let count = self
            .0
            .owners
            .get()
            .checked_add(1)
            .expect("owner count overflow");
        self.0.owners.set(count);
        Self(self.0.clone())
    }
}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        let left = self.0.owners.get() - 1;
        self.0.owners.set(left);
        if left == 0 {
            // 在析构载荷之前撤销升级权限、释放 RefCell 借用。载荷的析构
            // 可以释放弱句柄，甚至尝试升级自身，但不能复活已经退役的值。
            let value = self.0.value.borrow_mut().take();
            drop(value);
        }
    }
}

impl<T> Weak<T> {
    pub(crate) fn strong_count(&self) -> usize {
        self.0.owners.get()
    }

    pub(crate) fn upgrade(&self) -> Option<Shared<T>> {
        let count = self.0.owners.get();
        if count == 0 {
            None
        } else {
            self.0
                .owners
                .set(count.checked_add(1).expect("owner count overflow"));
            Some(Shared(self.0.clone()))
        }
    }
}

impl<T> Clone for Weak<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;

    #[test]
    fn weak_handles_release_payload_at_last_owner_and_cannot_resurrect() {
        struct Payload {
            drops: Rc<Cell<usize>>,
            weak: Rc<RefCell<Option<Weak<Payload>>>>,
        }
        impl Drop for Payload {
            fn drop(&mut self) {
                assert!(self.weak.borrow().as_ref().unwrap().upgrade().is_none());
                self.drops.set(self.drops.get() + 1);
            }
        }
        let drops = Rc::new(Cell::new(0));
        let weak_slot = Rc::new(RefCell::new(None));
        let first = Shared::try_new(
            Payload {
                drops: drops.clone(),
                weak: weak_slot.clone(),
            },
            "payload",
        )
        .unwrap();
        let weak = Shared::downgrade(&first);
        *weak_slot.borrow_mut() = Some(weak.clone());
        let second = first.clone();
        assert_eq!(weak.strong_count(), 2);
        drop(first);
        let upgraded = weak.upgrade().unwrap();
        drop(second);
        assert_eq!(drops.get(), 0);
        drop(upgraded);
        assert_eq!(drops.get(), 1);
        assert_eq!(weak.strong_count(), 0);
        assert!(weak.upgrade().is_none());
        weak_slot.borrow_mut().take();
        drop(weak);
        assert_eq!(drops.get(), 1);
    }

    #[test]
    fn upgraded_handles_share_borrow_conflicts_and_mutations() {
        let first = Shared::try_new(41, "number").unwrap();
        let weak = Shared::downgrade(&first);
        let second = weak.upgrade().unwrap();
        let mut value = first.try_borrow_mut().unwrap();
        assert!(second.try_borrow().is_err());
        assert!(second.try_borrow_mut().is_err());
        *value += 1;
        drop(value);
        assert_eq!(*second.borrow(), 42);
        let read = first.borrow();
        assert!(second.try_borrow_mut().is_err());
        assert_eq!(*read, *second.try_borrow().unwrap());
    }

    #[test]
    fn panicking_payload_is_not_dropped_twice() {
        struct Payload(Rc<Cell<usize>>);
        impl Drop for Payload {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
                panic!("payload destructor");
            }
        }
        let drops = Rc::new(Cell::new(0));
        let value = Shared::try_new(Payload(drops.clone()), "payload").unwrap();
        let weak = Shared::downgrade(&value);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(value))).is_err());
        assert!(weak.upgrade().is_none());
        drop(weak);
        assert_eq!(drops.get(), 1);
    }
}
