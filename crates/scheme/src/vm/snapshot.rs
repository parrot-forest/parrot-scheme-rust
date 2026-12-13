use super::{Bundle, Continuation, Dynamic, DynamicKind, Frame, Vm};
use crate::{Error, Result, heap::Value};
use alloc::{boxed::Box, vec::Vec};

fn copy_slice<T, U>(vm: &Vm, source: &[T], copy: impl Fn(&Vm, &T) -> Result<U>) -> Result<Vec<U>> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(source.len())
        .map_err(|_| Error::allocation_failed("Continuation snapshot allocation failed"))?;
    for chunk in source.chunks(128) {
        vm.charge_work(0)?;
        for element in chunk {
            result.push(copy(vm, element)?);
        }
    }
    Ok(result)
}

fn bundle(vm: &Vm, values: &[Value]) -> Result<Bundle> {
    copy_slice(vm, values, |_, value| Ok(value.clone()))
}

fn dynamic(vm: &Vm, entry: &Dynamic) -> Result<Dynamic> {
    let kind = match &entry.kind {
        DynamicKind::Handler(handler) => DynamicKind::Handler(handler.clone()),
        DynamicKind::Wind {
            before,
            after,
            handlers,
        } => DynamicKind::Wind {
            before: before.clone(),
            after: after.clone(),
            handlers: dynamics(vm, handlers)?,
        },
    };
    Ok(Dynamic { id: entry.id, kind })
}

pub(super) fn dynamics(vm: &Vm, entries: &[Dynamic]) -> Result<Vec<Dynamic>> {
    copy_slice(vm, entries, dynamic)
}

pub(super) fn boxed(target: Continuation) -> Result<Box<Continuation>> {
    <Box<_> as fallible_collections::FallibleBox<_>>::try_new(target)
        .map_err(|_| Error::allocation_failed("Continuation transfer allocation failed"))
}

fn frame(vm: &Vm, frame: &Frame) -> Result<Frame> {
    Ok(match frame {
        Frame::Code {
            function,
            ip,
            env,
            stack,
        } => Frame::Code {
            function: *function,
            ip: *ip,
            env: env.clone(),
            stack: copy_slice(vm, stack, |vm, values| bundle(vm, values))?,
        },
        Frame::WindEnter(entry, thunk) => Frame::WindEnter(dynamic(vm, entry)?, thunk.clone()),
        Frame::WindExit(entry) => Frame::WindExit(dynamic(vm, entry)?),
        Frame::Preserve(values) => Frame::Preserve(bundle(vm, values)?),
        Frame::Raised {
            dynamic: entries,
            continuable,
        } => Frame::Raised {
            dynamic: dynamics(vm, entries)?,
            continuable: *continuable,
        },
        Frame::Transfer {
            target,
            values,
            entering,
        } => Frame::Transfer {
            target: boxed(copy(
                vm,
                &target.frames,
                &target.dynamic,
                target.activation,
            )?)?,
            values: bundle(vm, values)?,
            entering: entering
                .as_ref()
                .map(|entry| dynamic(vm, entry))
                .transpose()?,
        },
        Frame::Receiver(value) => Frame::Receiver(value.clone()),
        Frame::ReaderPeek {
            owner,
            offset,
            token,
            buffer,
        } => Frame::ReaderPeek {
            owner: owner.clone(),
            offset: *offset,
            token: token.clone(),
            buffer: buffer.clone(),
        },
        Frame::LibraryInitialized(id) => Frame::LibraryInitialized(*id),
        Frame::HandlerExit(id) => Frame::HandlerExit(*id),
    })
}

pub(super) fn copy(
    vm: &Vm,
    frames: &[Frame],
    entries: &[Dynamic],
    activation: u64,
) -> Result<Continuation> {
    Ok(Continuation {
        frames: copy_slice(vm, frames, frame)?,
        dynamic: dynamics(vm, entries)?,
        activation,
    })
}

// Captured heap snapshots are immutable. Restoring them still uses copy(), so
// repeated calls never share mutable operand stacks with the saved snapshot.
pub(super) fn shared(target: Continuation) -> Result<triomphe::Arc<Continuation>> {
    triomphe::Arc::try_new(target)
        .map_err(|_| Error::allocation_failed("Shared continuation allocation failed"))
}
