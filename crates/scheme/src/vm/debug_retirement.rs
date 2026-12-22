//! Old debugger storage is detached without allocation and retired before GC.
use super::{DebugSnapshot, Vm, execution_retirement::MAX_EXPANSION_DEPTH};
use crate::heap::Value;
use alloc::{boxed::Box, vec::Vec};

pub(super) type Slots = [Option<RetiredDebug>; MAX_EXPANSION_DEPTH + 1];

pub(super) struct RetiredDebug {
    snapshot: Option<Box<DebugSnapshot>>,
    indices: Vec<(usize, Value)>,
}
impl RetiredDebug {
    /// A unit releases one index, string, map entry, empty container, or frame
    /// with empty containers. Map operations/allocator deallocation are not a
    /// constant wall-clock guarantee; the number of owned entries is bounded.
    /// SourceSpan origin/expansion subtrees still use their existing Drop;
    /// source-tree retirement is a separate contract from these containers.
    fn advance(&mut self) -> bool {
        for _ in 0..64 {
            if self.indices.pop().is_some() {
                continue;
            }
            let Some(snapshot) = self.snapshot.as_mut() else {
                return true;
            };
            if let Some(frame) = snapshot.frames.last_mut() {
                if let Some(environment) = frame.environments.last_mut() {
                    if environment.pop_last().is_none() {
                        frame.environments.pop();
                    }
                } else if frame.operands.pop().is_none() {
                    snapshot.frames.pop();
                }
            } else if snapshot.globals.pop_last().is_none() && snapshot.arguments.pop().is_none() {
                // All variable-size ownership is now empty; the remaining
                // scalar strings/source handles have fixed multiplicity.
                self.snapshot = None;
            }
        }
        self.snapshot.is_none() && self.indices.is_empty()
    }
}

impl Vm {
    pub(super) fn retire_debug_failure(&mut self) {
        // Submission may retire a snapshot and fail before the first cleanup
        // slice. An empty second handoff must not replace that occupied slot.
        if self.debugger.failure.is_none() && self.control.debug_failure_frames.capacity() == 0 {
            return;
        }
        let depth = self.control.activations.len();
        let snapshot = self.debugger.failure.take();
        let indices = core::mem::take(&mut self.control.debug_failure_frames);
        let slot = &mut self.control.retirement_mut().retired_debug[depth];
        assert!(
            slot.is_none(),
            "debug retirement admission was not drained"
        );
        *slot = Some(RetiredDebug { snapshot, indices });
    }
    pub(super) fn has_debug_retirement(&self) -> bool {
        self.control
            .retirement()
            .is_some_and(|r| r.retired_debug.iter().any(Option::is_some))
    }
    pub(super) fn advance_debug_retirement(&mut self) {
        if let Some(r) = self.control.retirement.as_deref_mut()
            && let Some(slot) = r.retired_debug.iter_mut().find(|slot| slot.is_some())
            && slot.as_mut().unwrap().advance()
        {
            *slot = None;
        }
    }
}

#[cfg(test)]
#[path = "debug_retirement_tests.rs"]
mod tests;
