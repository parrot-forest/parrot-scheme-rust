//! Keep post-update admission in its original error order, without blocking scans.
use super::{Bundle, Continuation, Dynamic, Frame, Vm, retirement::RetiredContinuation};
use crate::{Result, heap::Value};
use alloc::vec::Vec;

pub(super) struct Successor {
    pub(super) target: Option<Continuation>,
    pub(super) values: Option<Bundle>,
    pub(super) entering: Option<Dynamic>,
    pub(super) hook: Value,
}
impl Successor {
    pub(super) fn preserve(values: Bundle, hook: Value) -> Self {
        Self {
            target: None,
            values: Some(values),
            entering: None,
            hook,
        }
    }
    pub(super) fn transfer(
        target: Continuation,
        values: Bundle,
        entering: Option<Dynamic>,
        hook: Value,
    ) -> Self {
        Self {
            target: Some(target),
            values: Some(values),
            entering,
            hook,
        }
    }
    fn take_retirement(&mut self) -> Option<RetiredContinuation> {
        if let Some(target) = self.target.take() {
            Some(RetiredContinuation::new(target))
        } else if let Some(context) = self.entering.take() {
            Some(RetiredContinuation::dynamic(context))
        } else {
            self.values.take().map(RetiredContinuation::values)
        }
    }
}
impl Drop for Successor {
    fn drop(&mut self) {
        if let Some(context) = self.entering.take() {
            drop(RetiredContinuation::dynamic(context));
        }
        // Continuation already has a nonrecursive destructor; values are leaves.
    }
}

pub(super) struct RetiredUpdate {
    handlers: Option<Vec<Dynamic>>,
    successor: Option<Successor>,
    active: Option<RetiredContinuation>,
}
impl RetiredUpdate {
    pub(super) fn new(handlers: Option<Vec<Dynamic>>, successor: Option<Successor>) -> Self {
        Self {
            handlers,
            successor,
            active: None,
        }
    }
    pub(super) fn workspace_bytes(&self) -> usize {
        self.active
            .as_ref()
            .map_or(0, RetiredContinuation::workspace_bytes)
    }
    pub(super) fn advance(&mut self, limit: usize) -> Result<bool> {
        if let Some(active) = &mut self.active {
            if active.advance(64, limit)? {
                self.active = None;
            }
            return Ok(false);
        }
        self.active = if let Some(dynamic) = self.handlers.take() {
            Some(RetiredContinuation::new(Continuation {
                frames: Vec::new(),
                dynamic,
                activation: 0,
            }))
        } else {
            self.successor.as_mut().and_then(Successor::take_retirement)
        };
        if self.active.is_none() {
            self.successor = None;
            return Ok(true);
        }
        Ok(false)
    }
}
impl Drop for RetiredUpdate {
    fn drop(&mut self) {
        if let Some(dynamic) = self.handlers.take() {
            drop(RetiredContinuation::new(Continuation {
                frames: Vec::new(),
                dynamic,
                activation: 0,
            }));
        }
    }
}

impl Vm {
    pub(super) fn commit_dynamic_successor(&mut self, successor: &mut Successor) -> Result<()> {
        if successor.values.is_none() {
            // A refused frame was already handed to admission retirement. It
            // must never be installed a second time, even by an internal retry.
            return Ok(());
        }
        if successor.target.is_some() {
            // Dynamic charging/reservation finishes before this allocation.
            let target = Self::box_transfer_input(&mut successor.target)?;
            self.push_frame(Frame::Transfer {
                target,
                values: successor.values.take().unwrap(),
                entering: successor.entering.take(),
            })?;
        } else {
            self.push_frame(Frame::Preserve(successor.values.take().unwrap()))?;
        }
        self.control.pending = Some((successor.hook.clone(), Vec::new()));
        self.record_control_usage()
    }
}
