//! Fault injection at the production library state and frame publication boundary.
use super::{Frame, RunState, Vm};
#[cfg(test)]
use crate::ErrorKind;
use crate::{Result, heap::Value};

pub struct LibraryStateProbe {
    vm: Vm,
    library: usize,
    resume: Option<Frame>,
}
impl LibraryStateProbe {
    pub fn new(existing: usize, empty_frames: bool) -> Result<Self> {
        let mut vm = Vm::default();
        vm.enable_interaction()?;
        vm.eval("(define kept 42)")?;
        vm.start("kept")?;
        let resume = vm.pop_frame();
        assert!(matches!(resume, Some(Frame::Code { .. })));
        vm.clear_frames();
        vm.drain_execution_retirement(None)?;
        for id in 0..existing {
            vm.library_states.try_reserve(1)?;
            vm.library_states.insert_reserved(id, true);
        }
        if empty_frames {
            vm.control.frames = alloc::vec::Vec::new();
        } else {
            vm.control.frames.try_reserve(1).unwrap();
        }
        let library = usize::MAX;
        vm.control.library_initializers.try_reserve(1)?;
        vm.control
            .library_initializers
            .insert_reserved(library, Value::Primitive("values"));
        Ok(Self {
            vm,
            library,
            resume,
        })
    }
    pub fn perform(&mut self) -> Result<bool> {
        self.vm.invoke_library(self.library, None)
    }
    pub fn complete(&mut self) -> Result<()> {
        self.vm.complete_library_initialization(self.library)
    }
    pub fn completed(&self) -> bool {
        self.vm.library_initialized(self.library)
    }
    pub fn recover_completion(&mut self) -> Result<()> {
        if !self.completed() {
            self.complete()?;
        }
        assert!(self.completed());
        assert!(!self.perform()?);
        self.vm.cancel();
        assert_eq!(
            self.vm.run_slice(1).unwrap_err().kind,
            crate::ErrorKind::Cancelled
        );
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
    pub fn rejected_without_publication(&self) -> bool {
        !self.vm.library_states.contains_key(&self.library)
            && self.vm.control.frames.is_empty()
            && self.vm.control.pending.is_none()
    }
    pub fn recover(&mut self) -> Result<()> {
        self.vm.drain_execution_retirement(None)?;
        if !self.vm.library_states.contains_key(&self.library) {
            assert!(self.perform()?);
        }
        assert_eq!(self.vm.library_states.get(&self.library), Some(&false));
        assert_eq!(self.vm.control.frames.len(), 1);
        assert!(
            matches!(self.vm.control.frames[0], Frame::LibraryInitialized(id) if id == self.library)
        );
        self.vm.control.frames.try_reserve(1).unwrap();
        self.vm
            .control
            .frames
            .insert(0, self.resume.take().unwrap());
        let mut completed = false;
        for _ in 0..1000 {
            if let RunState::Complete(_) = self.vm.run_slice(1)? {
                completed = true;
                break;
            }
        }
        assert!(completed);
        assert!(self.vm.library_initialized(self.library));
        assert!(!self.perform()?);
        assert_eq!(self.vm.eval("kept")?.values, ["42"]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_state_sparse_ids_initialize_once_and_preserve_session() {
        for existing in [0, 4, 64] {
            for empty_frames in [false, true] {
                let mut probe = LibraryStateProbe::new(existing, empty_frames).unwrap();
                assert!(probe.perform().unwrap());
                probe.recover().unwrap();
                for id in 0..existing {
                    assert!(probe.vm.library_initialized(id));
                }
            }
        }
    }

    #[test]
    fn library_state_frame_limit_failure_does_not_poison_initialization() {
        let mut probe = LibraryStateProbe::new(0, true).unwrap();
        let frames = probe.vm.limits.frames;
        probe.vm.limits.frames = 0;
        assert_eq!(probe.perform().unwrap_err().kind, ErrorKind::Resource);
        assert!(probe.rejected_without_publication());
        probe.vm.limits.frames = frames;
        probe.recover().unwrap();
    }

    #[test]
    fn library_state_incomplete_and_continuation_reentry_are_rejected() {
        let mut probe = LibraryStateProbe::new(0, false).unwrap();
        assert!(probe.perform().unwrap());
        assert_eq!(probe.perform().unwrap_err().kind, ErrorKind::Assertion);
        assert_eq!(probe.vm.control.frames.len(), 1);
        probe.recover().unwrap();
        probe.vm.start("kept").unwrap();
        probe
            .vm
            .push_frame(Frame::LibraryInitialized(probe.library))
            .unwrap();
        probe.vm.control.pending = Some((Value::Primitive("values"), alloc::vec::Vec::new()));
        let mut rejected = false;
        for _ in 0..1000 {
            if let Err(error) = probe.vm.run_slice(1) {
                assert_eq!(error.kind, ErrorKind::Assertion);
                rejected = true;
                break;
            }
        }
        assert!(rejected);
        assert!(probe.vm.library_initialized(probe.library));
        assert_eq!(probe.vm.eval("kept").unwrap().values, ["42"]);
    }
}
