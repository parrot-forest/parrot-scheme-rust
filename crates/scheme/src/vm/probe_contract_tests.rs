//! Baseline behavior for operations also covered by allocator injection.
use super::{
    environment_publication_probe::EnvironmentPublicationProbe,
    environment_temporary_probe::{EnvironmentInputProbe, EnvironmentTemporaryProbe},
    invoke_inputs::InvokeInputProbe,
    library_state_probe::LibraryStateProbe,
    numeric_operand_probe::NumericOperandsProbe,
    record_temporary_probe::RecordTemporaryProbe,
};
use crate::{ErrorKind, Result};

fn drain(mut step: impl FnMut() -> Result<bool>) -> Result<()> {
    for _ in 0..256 {
        if step()? {
            return Ok(());
        }
    }
    panic!("retirement did not complete")
}

#[test]
fn import_tables_transfer_ownership_and_remain_collectible() -> Result<()> {
    for kind in 0..2 {
        let mut p = EnvironmentPublicationProbe::new(kind, 129)?;
        let start = p.heap_usage();
        assert_eq!(p.table_len(), if kind == 1 { 129 } else { 0 });
        assert_eq!(p.references(), 130);
        p.perform()?;
        assert_eq!(p.table_len(), 0);
        if kind == 0 {
            assert_eq!(p.heap_usage().0, start.0 + 1);
        } else {
            assert_eq!(p.heap_usage(), start);
        }
        drain(|| p.advance())?;
        if kind == 1 {
            assert_eq!(p.references(), 1);
        }
        p.recover()?;
        assert_eq!(p.references(), 1);
    }
    Ok(())
}

#[test]
fn export_and_invalid_imports_preserve_the_managed_heap() -> Result<()> {
    for kind in 0..4 {
        let mut p = EnvironmentTemporaryProbe::new(kind, 65)?;
        let start = p.heap_usage();
        p.perform()?;
        assert_eq!(p.heap_usage(), start);
        drain(|| p.advance())?;
        p.recover()?;
    }
    for (kind, expected) in [(0, ErrorKind::Assertion), (1, ErrorKind::Library)] {
        let mut p = EnvironmentInputProbe::new(kind, 65)?;
        let start = p.heap_usage();
        let failure = p.perform().unwrap_err();
        assert_eq!(failure.kind, expected);
        assert!(!EnvironmentInputProbe::diagnostic_failed(&failure));
        assert_eq!(p.heap_usage(), start);
        drain(|| p.advance())?;
        p.recover()?;
    }
    Ok(())
}

#[test]
fn port_token_and_custom_position_commit_once() -> Result<()> {
    let mut token = InvokeInputProbe::token_start(129)?;
    token.perform()?;
    token.recover()?;
    for op in [
        "%custom-position-result",
        "%custom-seek-result",
        "%custom-marked-result",
    ] {
        let (mut p, root) = InvokeInputProbe::custom_position(op)?;
        p.check_position(&root, op, false)?;
        p.perform()?;
        p.check_position(&root, op, true)?;
        p.recover()?;
    }
    Ok(())
}

#[test]
fn library_completion_prevents_duplicate_initializers() -> Result<()> {
    for existing in [0, 63, 128] {
        let mut p = LibraryStateProbe::new(existing, false)?;
        assert!(p.perform()?);
        assert!(!p.completed());
        p.complete()?;
        assert!(p.completed());
        assert!(!p.perform()?);
        p.recover_completion()?;
    }
    Ok(())
}

#[test]
fn numeric_fold_budget_failure_retires_pending_operands() -> Result<()> {
    for kind in [4, 5] {
        let mut p = NumericOperandsProbe::new(kind, 129)?;
        assert_eq!(p.perform().unwrap_err().kind, ErrorKind::Resource);
        drain(|| p.advance())?;
        p.recover()?;
    }
    Ok(())
}

#[test]
fn registered_uids_keep_identity_after_cancelled_submission() -> Result<()> {
    for count in [32, 63, 64, 65, 129] {
        let mut p = RecordTemporaryProbe::new(9, 17)?;
        p.seed_uids(count)?;
        p.check_uids(count);
        p.recover()?;
        p.retry_uid(count)?;
    }
    Ok(())
}
