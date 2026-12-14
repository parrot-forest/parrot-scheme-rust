//! Ownership displaced by execution reset, separate from error unwinding.
use super::{
    Bundle, Continuation, Dynamic, Frame, Vm, execution_retirement::MAX_EXPANSION_DEPTH,
    retirement::RetiredContinuation,
};
use crate::{Cancellation, Result, heap::Value};
use alloc::vec::Vec;

pub(super) type Slots = [Option<RetiredReset>; MAX_EXPANSION_DEPTH + 1];

#[derive(Default)]
pub(super) struct RetiredReset {
    frames: Option<Vec<Frame>>,
    // An expansion escape can replace dynamics before transfer replaces them
    // again. Each dispatch drains this slot before it executes the next step.
    dynamics: [Option<Vec<Dynamic>>; 2],
    native: Option<crate::native_work::PendingWork>,
    pending: Option<(Value, Bundle)>,
    result: Option<Bundle>,
    update: Option<super::dynamic_successor::RetiredUpdate>,
    removed: Option<Dynamic>,
    return_frame: Option<Frame>,
    diagnostic: Option<Frame>,
    invocation_args: Option<Bundle>,
    numeric_operands: Option<crate::numeric::operands::RetiredOperands>,
    record_fields: Option<Vec<(triomphe::Arc<str>, bool)>>,
    record_values: Option<Bundle>,
    construction: Option<super::construction::ConstructionStorage>,
    condition_values: Option<Bundle>,
    export_workspace: Option<super::export_datum::ExportWorkspace>,
    evaluation_inputs: [Option<crate::compiler::syntax_rules::retirement::RetiredSyntax>; 2],
    evaluation_metadata: [Option<crate::compiler::syntax_rules::retirement::RetiredSyntax>; 2],
    transfer_target: Option<Continuation>,
    transfer_values: Option<Bundle>,
    transfer_entering: Option<Dynamic>,
    active: Option<RetiredContinuation>,
}
impl RetiredReset {
    fn workspace_bytes(&self) -> usize {
        self.active
            .as_ref()
            .map_or(0, RetiredContinuation::workspace_bytes)
            + self
                .update
                .as_ref()
                .map_or(0, super::dynamic_successor::RetiredUpdate::workspace_bytes)
            + self
                .export_workspace
                .as_ref()
                .map_or(0, super::export_datum::ExportWorkspace::workspace_bytes)
            + self
                .evaluation_inputs
                .iter()
                .flatten()
                .map(crate::compiler::syntax_rules::retirement::RetiredSyntax::workspace_bytes)
                .sum::<usize>()
            + self
                .evaluation_metadata
                .iter()
                .flatten()
                .map(crate::compiler::syntax_rules::retirement::RetiredSyntax::workspace_bytes)
                .sum::<usize>()
    }
    fn advance(&mut self, limit: usize) -> Result<bool> {
        let other = self.workspace_bytes().saturating_sub(
            self.export_workspace
                .as_ref()
                .map_or(0, super::export_datum::ExportWorkspace::workspace_bytes),
        );
        if let Some(workspace) = &mut self.export_workspace {
            if workspace.advance(limit.saturating_sub(other))? {
                self.export_workspace = None;
            }
            return Ok(false);
        }
        if let Some(index) = self.evaluation_inputs.iter().position(Option::is_some) {
            let other = self.workspace_bytes().saturating_sub(
                self.evaluation_inputs[index]
                    .as_ref()
                    .unwrap()
                    .workspace_bytes(),
            );
            if self.evaluation_inputs[index]
                .as_mut()
                .unwrap()
                .advance(64, limit.saturating_sub(other))?
            {
                self.evaluation_inputs[index] = None;
            }
            return Ok(false);
        }
        if let Some(index) = self.evaluation_metadata.iter().position(Option::is_some) {
            let other = self.workspace_bytes().saturating_sub(
                self.evaluation_metadata[index]
                    .as_ref()
                    .unwrap()
                    .workspace_bytes(),
            );
            if self.evaluation_metadata[index]
                .as_mut()
                .unwrap()
                .advance(64, limit.saturating_sub(other))?
            {
                self.evaluation_metadata[index] = None;
            }
            return Ok(false);
        }
        if let Some(snapshot) = &mut self.construction {
            if snapshot.advance() {
                self.construction = None;
            }
            return Ok(false);
        }
        if let Some(operands) = &mut self.numeric_operands {
            if operands.advance(64) {
                self.numeric_operands = None;
            }
            return Ok(false);
        }
        if let Some(fields) = &mut self.record_fields {
            for _ in 0..64 {
                if fields.pop().is_none() {
                    break;
                }
            }
            if fields.is_empty() {
                self.record_fields = None;
            }
            return Ok(false);
        }
        if let Some(values) = &mut self.record_values {
            for _ in 0..64 {
                if values.pop().is_none() {
                    break;
                }
            }
            if values.is_empty() {
                self.record_values = None;
            }
            return Ok(false);
        }
        if let Some(values) = &mut self.condition_values {
            for _ in 0..64 {
                if values.pop().is_none() {
                    break;
                }
            }
            if values.is_empty() {
                self.condition_values = None;
            }
            return Ok(false);
        }
        if let Some(native) = &mut self.native {
            if native.retire_slice(64) {
                self.native = None;
            }
            return Ok(false);
        }
        if let Some(update) = &mut self.update {
            let other = self
                .active
                .as_ref()
                .map_or(0, RetiredContinuation::workspace_bytes);
            if update.advance(limit.saturating_sub(other))? {
                self.update = None;
            }
            return Ok(false);
        }
        if let Some(active) = &mut self.active {
            if active.advance(64, limit)? {
                self.active = None;
            }
            return Ok(false);
        }
        self.active = if let Some(frames) = self.frames.take() {
            Some(RetiredContinuation::new(Continuation {
                frames,
                dynamic: Vec::new(),
                activation: 0,
            }))
        } else if let Some(dynamic) = self.dynamics.iter_mut().find_map(Option::take) {
            Some(RetiredContinuation::new(Continuation {
                frames: Vec::new(),
                dynamic,
                activation: 0,
            }))
        } else if let Some(context) = self.removed.take() {
            Some(RetiredContinuation::dynamic(context))
        } else if let Some(frame) = self.diagnostic.take() {
            Some(RetiredContinuation::frame(frame))
        } else if let Some(frame) = self.return_frame.take() {
            Some(RetiredContinuation::frame(frame))
        } else if let Some(target) = self.transfer_target.take() {
            Some(RetiredContinuation::new(target))
        } else if let Some(context) = self.transfer_entering.take() {
            Some(RetiredContinuation::dynamic(context))
        } else if let Some(values) = self.invocation_args.take() {
            Some(RetiredContinuation::values(values))
        } else if let Some(values) = self.transfer_values.take() {
            Some(RetiredContinuation::values(values))
        } else if let Some((_, values)) = self.pending.take() {
            Some(RetiredContinuation::values(values))
        } else {
            self.result.take().map(RetiredContinuation::values)
        };
        Ok(self.active.is_none())
    }
}
impl Drop for RetiredReset {
    fn drop(&mut self) {
        if let Some(frame) = self.diagnostic.take() {
            drop(RetiredContinuation::frame(frame));
        }
        if let Some(frame) = self.return_frame.take() {
            drop(RetiredContinuation::frame(frame));
        }
        if let Some(context) = self.transfer_entering.take() {
            drop(RetiredContinuation::dynamic(context));
        }
        if let Some(context) = self.removed.take() {
            drop(RetiredContinuation::dynamic(context));
        }
        if let Some(frames) = self.frames.take() {
            drop(RetiredContinuation::new(Continuation {
                frames,
                dynamic: Vec::new(),
                activation: 0,
            }));
        }
        for dynamic in self.dynamics.iter_mut().filter_map(Option::take) {
            drop(RetiredContinuation::new(Continuation {
                frames: Vec::new(),
                dynamic,
                activation: 0,
            }));
        }
    }
}
impl Vm {
    fn retire_evaluation_metadata(
        &mut self,
        metadata: crate::compiler::syntax_rules::retirement::RetiredSyntax,
    ) {
        if !self.is_running() {
            return;
        }
        let slot = self
            .reset_slot()
            .evaluation_metadata
            .iter_mut()
            .find(|slot| slot.is_none())
            .expect("at most two environment metadata owners per dispatch");
        *slot = Some(metadata);
    }
    pub(crate) fn retire_evaluation_imports(&mut self, imports: crate::libraries::SharedImports) {
        if !imports.is_empty() {
            self.retire_evaluation_metadata(
                crate::compiler::syntax_rules::retirement::RetiredSyntax::shared_imports(imports),
            );
        }
    }
    pub(crate) fn retire_evaluation_table(&mut self, imports: crate::libraries::Imports) {
        if !imports.is_empty() {
            self.retire_evaluation_metadata(
                crate::compiler::syntax_rules::retirement::RetiredSyntax::imports(imports),
            );
        }
    }
    pub(crate) fn retire_evaluation_entries(
        &mut self,
        entries: crate::name_table::IntoEntries<crate::libraries::Binding>,
    ) {
        if entries.len() != 0 {
            self.retire_evaluation_metadata(
                crate::compiler::syntax_rules::retirement::RetiredSyntax::import_entries(entries),
            );
        }
    }
    pub(crate) fn retire_evaluation_input(&mut self, input: crate::Datum) {
        use crate::compiler::syntax_rules::retirement::RetiredSyntax;
        if matches!(&input, crate::Datum::Unspecified)
            || matches!(&input, crate::Datum::Vector(items) if items.is_empty())
        {
            return;
        }
        let input = RetiredSyntax::runtime(input);
        if !self.is_running() {
            return;
        }
        // Either one compiled form/expression, or completed specs and the one
        // pending spec whose collection reservation failed. Failed export has
        // a distinct slot; expansion callbacks have distinct activations.
        let slot = self
            .reset_slot()
            .evaluation_inputs
            .iter_mut()
            .find(|item| item.is_none())
            .expect("at most two evaluation input roots per dispatch");
        *slot = Some(input);
    }
    pub(crate) fn retire_export_workspace(
        &mut self,
        workspace: super::export_datum::ExportWorkspace,
    ) {
        if !self.is_running() || workspace.is_empty() {
            return;
        }
        // Only a failed conversion leaves a partial tree, and its caller exits
        // before converting another argument. Expansion callbacks use a distinct
        // activation, so they cannot overwrite this owner.
        let slot = self.reset_slot();
        assert!(
            slot.export_workspace.is_none(),
            "one failed export per dispatch"
        );
        slot.export_workspace = Some(workspace);
    }
    pub(crate) fn retire_construction(
        &mut self,
        storage: super::construction::ConstructionStorage,
    ) {
        if self.is_running() && storage.needs_retirement() {
            let slot = &mut self.reset_slot().construction;
            assert!(slot.is_none(), "one construction workspace per dispatch");
            *slot = Some(storage);
        }
    }
    pub(crate) fn retire_record_fields(&mut self, fields: Vec<(triomphe::Arc<str>, bool)>) {
        if !self.is_running() || fields.len() <= 1 {
            return;
        }
        let slot = self.reset_slot();
        assert!(
            slot.record_fields.is_none(),
            "one record field owner per dispatch"
        );
        slot.record_fields = Some(fields);
    }
    pub(crate) fn retire_condition_values(&mut self, values: Bundle) {
        // Internal standard errors hold at most four components. Compound
        // construction has one partial or one rejected complete owner, never
        // both; nested expansion activations have independent slots.
        if !self.is_running() || values.len() <= 4 {
            return;
        }
        let slot = self.reset_slot();
        assert!(
            slot.condition_values.is_none(),
            "one condition value owner per dispatch"
        );
        slot.condition_values = Some(values);
    }
    pub(crate) fn retire_record_values(&mut self, values: Bundle) {
        // A well-formed field specification owns exactly two fixed values.
        if !self.is_running() || values.len() <= 2 {
            return;
        }
        let slot = self.reset_slot();
        assert!(
            slot.record_values.is_none(),
            "one record value owner per dispatch"
        );
        slot.record_values = Some(values);
    }

    pub(crate) fn retire_numeric_operands(
        &mut self,
        values: crate::numeric::operands::RetiredOperands,
    ) {
        if !self.is_running() || values.len() <= 1 {
            return;
        }
        // A dispatch either rejects its collection, retains the final unused
        // operands, or transfers them to one native work item. These are
        // mutually exclusive owners; nested activations have separate slots.
        let slot = self.reset_slot();
        assert!(
            slot.numeric_operands.is_none(),
            "one numeric operand owner per dispatch"
        );
        slot.numeric_operands = Some(values);
    }
    fn reset_slot(&mut self) -> &mut RetiredReset {
        let depth = self.control.activations.len();
        let slot = self.control.retired_reset[depth].get_or_insert_with(RetiredReset::default);
        assert!(
            slot.active.is_none(),
            "reset admission must drain older retirement"
        );
        slot
    }
    // One successful mutator/update dispatch can finish one diagnostic owner.
    // Maintenance drains this slot before another dispatch can replace it.
    pub(super) fn retire_completed_diagnostic(&mut self) {
        if self.native_work.is_some()
            || self.control.delivery_pending
            || self.control.pending_successor
            || self.control.dynamic_update.is_some()
        {
            return;
        }
        if let Some(frame) = self.control.diagnostic_frame.take() {
            let slot = self.reset_slot();
            assert!(
                slot.diagnostic.is_none(),
                "one completed diagnostic per dispatch"
            );
            slot.diagnostic = Some(frame);
        }
    }
    pub(super) fn retire_invocation_arguments(&mut self, values: Bundle) {
        if values.len() <= 1 {
            return;
        }
        // This is the one still-owned input at invoke's final exit, not a slot
        // per Apply iteration. Inputs moved to callees are their responsibility.
        // No same-depth invoke occurs before the next maintenance boundary;
        // expansion callbacks have a separate activation depth.
        let slot = self.reset_slot();
        assert!(
            slot.invocation_args.is_none(),
            "one final invocation input per dispatch"
        );
        slot.invocation_args = Some(values);
    }
    pub(super) fn retire_reset_frames(&mut self) {
        let frames = core::mem::take(&mut self.control.frames);
        let native = self.native_work.take();
        if frames.is_empty() && native.is_none() {
            return;
        }
        let slot = self.reset_slot();
        if !frames.is_empty() {
            assert!(slot.frames.is_none(), "one frame reset per dispatch");
            slot.frames = Some(frames);
        }
        if native.is_some() {
            assert!(slot.native.is_none(), "one native reset per dispatch");
            slot.native = native;
        }
    }
    pub(super) fn replace_reset_dynamic(&mut self, dynamic: Vec<Dynamic>) {
        let old = core::mem::replace(&mut self.control.dynamic, dynamic);
        if old.is_empty() {
            return;
        }
        let slot = self
            .reset_slot()
            .dynamics
            .iter_mut()
            .find(|s| s.is_none())
            .expect("at most escape and transfer dynamics per dispatch");
        *slot = Some(old);
    }
    pub(super) fn retire_removed_dynamic(&mut self, context: Dynamic) {
        if matches!(context.kind, super::DynamicKind::Handler(_)) {
            return;
        }
        let slot = self.reset_slot();
        assert!(slot.removed.is_none(), "one wind removal per dispatch");
        slot.removed = Some(context);
    }
    pub(super) fn retire_reset_control_values(&mut self) {
        let update = self
            .control
            .dynamic_update
            .take()
            .map(super::dynamic_update::DynamicUpdate::into_retired);
        self.replace_reset_dynamic(Vec::new());
        let pending = self.control.pending.take();
        self.control.pending_successor = false;
        // Values do not own execution trees. Discarding at most one leaf is a
        // fixed-size fast path, avoiding a cleanup turn after ordinary results.
        let result = self.control.result.take().filter(|values| values.len() > 1);
        self.control.delivery_pending = false;
        if pending.is_none() && result.is_none() && update.is_none() {
            return;
        }
        let slot = self.reset_slot();
        if update.is_some() {
            assert!(slot.update.is_none(), "one update reset per admission");
            slot.update = update;
        }
        if pending.is_some() {
            assert!(slot.pending.is_none(), "one pending reset per admission");
            slot.pending = pending;
        }
        if result.is_some() {
            assert!(slot.result.is_none(), "one result reset per admission");
            slot.result = result;
        }
    }
    pub(super) fn retire_delivery_values(&mut self, values: Bundle) {
        // Empty/single values have bounded destruction. Wide bundles belong to
        // this one dispatch until maintenance finishes, before another return.
        if values.len() <= 1 {
            return;
        }
        let slot = self.reset_slot();
        assert!(slot.result.is_none(), "one old result per return dispatch");
        slot.result = Some(values);
    }
    pub(super) fn retire_return_frame(&mut self, frame: Frame) {
        let slot = self.reset_slot();
        assert!(
            slot.return_frame.is_none(),
            "one unconsumed return frame per dispatch"
        );
        slot.return_frame = Some(frame);
    }
    pub(super) fn retire_transfer_inputs(
        &mut self,
        target: Option<Continuation>,
        values: Option<Bundle>,
        entering: Option<Dynamic>,
    ) {
        let values = values.filter(|v| v.len() > 1);
        if target.is_none() && values.is_none() && entering.is_none() {
            return;
        }
        // transfer finishes by deferring delivery or scheduling a hook; it does
        // not call transfer again. A failed dispatch propagates before reuse.
        // Its saved arguments are distinct from an ignored incoming hook result.
        let slot = self.reset_slot();
        assert!(
            slot.transfer_target.is_none()
                && slot.transfer_values.is_none()
                && slot.transfer_entering.is_none(),
            "one transfer attempt per dispatch"
        );
        slot.transfer_target = target;
        slot.transfer_values = values;
        slot.transfer_entering = entering;
    }
    pub(super) fn has_reset_retirement(&self) -> bool {
        !self.control.import_buffers.is_empty()
            || self.control.retired_reset.iter().any(Option::is_some)
    }
    pub(super) fn advance_reset_retirement(&mut self, token: Option<&Cancellation>) -> Result<()> {
        if let Some(token) = token {
            token.check()?;
        }
        if !self.control.import_buffers.is_empty() {
            super::construction::release_bundles(&mut self.control.import_buffers);
            return Ok(());
        }
        let Some(index) = self.control.retired_reset.iter().position(Option::is_some) else {
            return Ok(());
        };
        let retired = self.control.retired_reset[index].as_mut().unwrap();
        let before = retired.workspace_bytes();
        let limit = self.heap.retirement_workspace_limit(before);
        let result = retired.advance(limit);
        self.heap
            .update_retirement_workspace(before, retired.workspace_bytes());
        if result? {
            self.control.retired_reset[index] = None;
        }
        Ok(())
    }
}

#[cfg(any(feature = "test-support", all(test, feature = "std")))]
pub struct ResetRetirementProbe {
    vm: Vm,
    marker: triomphe::Arc<str>,
}
#[cfg(any(feature = "test-support", all(test, feature = "std")))]
impl ResetRetirementProbe {
    pub fn new() -> Result<Self> {
        use super::{DynamicKind, primitives::Action};
        use alloc::{boxed::Box, vec};
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.drain_execution_retirement(None)?;
        let marker = triomphe::Arc::<str>::from("reset-refusal-probe");
        let value = || Value::Symbol(marker.clone());
        let mut continuation = Continuation {
            frames: vec![Frame::Preserve(vec![value(); 1024])],
            dynamic: Vec::new(),
            activation: 0,
        };
        for _ in 0..32 {
            continuation = Continuation {
                frames: vec![Frame::Transfer {
                    target: Box::new(continuation),
                    values: Vec::new(),
                    entering: None,
                }],
                dynamic: Vec::new(),
                activation: 0,
            };
        }
        vm.replace_frames(core::mem::take(&mut continuation.frames));
        vm.control.dynamic = vec![Dynamic {
            id: 0,
            kind: DynamicKind::Wind {
                before: Value::Boolean(false),
                after: Value::Boolean(false),
                handlers: (0..512)
                    .map(|i| Dynamic {
                        id: i,
                        kind: DynamicKind::Handler(value()),
                    })
                    .collect(),
            },
        }];
        vm.control.pending = Some((value(), vec![value(); 256]));
        vm.control.result = Some(vec![value(); 256]);
        vm.running = true;
        let Action::Work(work) = crate::primitives::call(&mut vm, "symbol=?", vec![value(); 512])?
        else {
            unreachable!()
        };
        vm.native_work = Some(work);
        Ok(Self { vm, marker })
    }
    pub fn handoff(&mut self) {
        self.vm.clear_frames();
        self.vm.retire_reset_control_values();
    }
    pub fn advance(&mut self) -> Result<bool> {
        self.vm.advance_execution_retirement(None)
    }
    pub fn references(&self) -> usize {
        triomphe::Arc::strong_count(&self.marker)
    }
    #[cfg(all(test, feature = "std"))]
    pub(super) fn marker(&self) -> triomphe::Arc<str> {
        self.marker.clone()
    }
}

#[cfg(any(feature = "test-support", all(test, feature = "std")))]
pub struct DeliveryRetirementProbe {
    vm: Vm,
    values: Bundle,
    marker: triomphe::Arc<str>,
}
#[cfg(any(feature = "test-support", all(test, feature = "std")))]
impl DeliveryRetirementProbe {
    pub fn new() -> Result<Self> {
        use super::DynamicKind;
        use alloc::vec;
        let mut vm = Vm::new(crate::Limits {
            heap_bytes: 16 << 20,
            ..Default::default()
        })?;
        vm.drain_execution_retirement(None)?;
        let marker = triomphe::Arc::<str>::from("delivery-refusal-probe");
        vm.control.dynamic = vec![Dynamic {
            id: 0,
            kind: DynamicKind::Wind {
                before: Value::Boolean(false),
                after: Value::Boolean(false),
                handlers: (0..1024)
                    .map(|id| Dynamic {
                        id,
                        kind: DynamicKind::Handler(Value::Symbol(marker.clone())),
                    })
                    .collect(),
            },
        }];
        vm.replace_frames(vec![
            Frame::Raised {
                dynamic: vec![],
                continuable: true,
            },
            Frame::Preserve(vec![Value::Boolean(true)]),
        ]);
        let values = vec![Value::Symbol(marker.clone()); 4096];
        Ok(Self { vm, values, marker })
    }
    pub fn handoff(&mut self) -> Result<()> {
        self.vm.deliver(core::mem::take(&mut self.values))
    }
    pub fn advance(&mut self) -> Result<bool> {
        if self.vm.has_execution_retirement() {
            self.vm.advance_execution_retirement(None)?;
        } else if self.vm.control.delivery_pending {
            self.vm.resume_delivery()?;
        }
        Ok(!self.vm.has_execution_retirement() && !self.vm.control.delivery_pending)
    }
    pub fn references(&self) -> usize {
        triomphe::Arc::strong_count(&self.marker)
    }
    #[cfg(all(test, feature = "std"))]
    pub(super) fn marker(&self) -> triomphe::Arc<str> {
        self.marker.clone()
    }
}
