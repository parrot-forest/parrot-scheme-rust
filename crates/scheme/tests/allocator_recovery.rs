include!("fixtures/heap_allocation_probe.rs");

#[cfg(feature = "test-support")]
#[test]
fn numeric_operands_real_allocator_rejections_recover_and_drop_without_allocating() {
    use parrot_scheme_rust::test_support::NumericOperandsProbe;
    const NAME: &str =
        "numeric_operands_real_allocator_rejections_recover_and_drop_without_allocating";
    const CHILD: &str = "PARROT_SCHEME_NUMERIC_OPERAND_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for (kind, width) in [(6, 4096), (7, 4096), (8, 129), (9, 17)]
        .into_iter()
        .chain((10..16).map(|kind| (kind, 17)))
    {
        let mut probe = NumericOperandsProbe::new(kind, width).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            (1..1024).contains(&requests),
            "kind {kind}, requests {requests}"
        );
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("numeric operand rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = NumericOperandsProbe::new(kind, width).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                ACTIVE.store(true, Ordering::Relaxed);
                let mut done = false;
                for _ in 0..1000 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn numeric_operands_semantic_and_work_budget_failures_retain_partial_buffers() {
    use parrot_scheme_rust::test_support::NumericOperandsProbe;
    const NAME: &str = "numeric_operands_semantic_and_work_budget_failures_retain_partial_buffers";
    const CHILD: &str = "PARROT_SCHEME_NUMERIC_DROP";
    if std::env::var_os(CHILD).is_none() {
        run_allocation_children(NAME, CHILD, &["observe"]);
        return;
    }
    limit_injection_to_current_thread();
    let mut failures = Vec::new();
    for kind in 0..6 {
        let mut probe = NumericOperandsProbe::new(kind, 4096).unwrap();
        NUMERIC_DROPS.store(0, Ordering::Relaxed);
        RECORD_NUMERIC_DROPS.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        RECORD_NUMERIC_DROPS.store(false, Ordering::Relaxed);
        assert_eq!(
            outcome.unwrap_err().kind,
            match kind {
                0..=2 => ErrorKind::Type,
                3 => ErrorKind::Assertion,
                _ => ErrorKind::Resource,
            }
        );
        let drops = NUMERIC_DROPS.load(Ordering::Relaxed);
        // Integer conversion creates a short-lived Number before its owned
        // BigInt result. Count those bounded intermediate drops separately.
        let intermediate = if kind == 2 { 4095 } else { 0 };
        if drops > intermediate + 4 {
            failures.push((kind, drops, intermediate));
        }
        let mut retired = 0;
        let mut done = false;
        for _ in 0..1000 {
            NUMERIC_DROPS.store(0, Ordering::Relaxed);
            RECORD_NUMERIC_DROPS.store(true, Ordering::Relaxed);
            done = probe.advance().unwrap();
            RECORD_NUMERIC_DROPS.store(false, Ordering::Relaxed);
            let drops = NUMERIC_DROPS.load(Ordering::Relaxed);
            assert!(
                drops <= 65,
                "kind {kind}, one slice dropped {drops} buffers"
            );
            retired += drops;
            if done {
                break;
            }
        }
        assert!(done);
        if retired < 4095 {
            failures.push((kind, retired, usize::MAX));
        }
        probe.recover().unwrap();
    }
    assert!(
        failures.is_empty(),
        "numeric drops (kind, observed, intermediate): {failures:?}"
    );
}

#[cfg(feature = "test-support")]
#[test]
fn managed_vector_real_allocator_rejections_preserve_payloads_recovery_and_drop() {
    use parrot_scheme_rust::test_support::InvokeInputProbe;
    const NAME: &str =
        "managed_vector_real_allocator_rejections_preserve_payloads_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_VECTOR_PUBLICATION_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for (kind, width) in
        (0..3).flat_map(|kind| [0, 1, 64, 65, 256, 257, 4096].map(|width| (kind, width)))
    {
        let mut probe = InvokeInputProbe::vector_publication(kind, width).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let baseline = probe.publish_vector();
        ACTIVE.store(false, Ordering::Relaxed);
        baseline.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            (2..32).contains(&requests),
            "kind {kind}, width {width}, requests {requests}"
        );
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!(
                "vector publication: kind {kind}, width {width}, request {ordinal}/{requests}"
            );
            let mut probe = InvokeInputProbe::vector_publication(kind, width).unwrap();
            let before = probe.references();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.publish_vector();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            // Invocation retirement releases a single argument as fixed-size
            // metadata. Wider inputs and all produced vectors remain retained.
            let fixed_argument = usize::from(kind == 0 && width == 1);
            assert!(
                probe.references() + fixed_argument >= before,
                "producer {kind} lost payload"
            );
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                let mut done = false;
                for _ in 0..1000 {
                    let before = probe.references();
                    done = probe.advance().unwrap();
                    assert!(before - probe.references() <= 65);
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn invocation_successor_real_allocator_rejections_preserve_recovery_and_drop() {
    use parrot_scheme_rust::test_support::InvocationSuccessorProbe;
    const NAME: &str = "invocation_successor_real_allocator_rejections_preserve_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_SUCCESSOR_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in 0..7 {
        let mut probe = InvocationSuccessorProbe::new(kind).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let baseline = probe.dispatch();
        ACTIVE.store(false, Ordering::Relaxed);
        baseline.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            (1..512).contains(&requests),
            "kind {kind}, requests {requests}"
        );
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("successor rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = InvocationSuccessorProbe::new(kind).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.dispatch();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn primitive_receiver_real_allocator_rejections_keep_inputs_and_recover() {
    use parrot_scheme_rust::test_support::InvokeInputProbe;
    const NAME: &str = "primitive_receiver_real_allocator_rejections_keep_inputs_and_recover";
    const CHILD: &str = "PARROT_SCHEME_RECEIVER_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for name in [
        "car",
        "+",
        "append",
        "string-append",
        "string=?",
        "string-ci=?",
        "boolean=?",
        "string",
        "string-hash",
        "string-upcase",
        "string-normalize-nfc",
        "bytevector=?",
        "string->utf8",
        "%port-token-start",
        "%syntax-render",
        "assertion-violation",
    ] {
        let mut probe = InvokeInputProbe::primitive(name, 4096).unwrap();
        let before = probe.references();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let original = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        let original_kind = original.err().map(|e| e.kind);
        let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..128).contains(&count), "{name}: {count} requests");
        assert!(probe.references() >= before);
        probe.recover().unwrap();
        for ordinal in 1..=count {
            let mut probe = InvokeInputProbe::primitive(name, 4096).unwrap();
            let before = probe.references();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            let error = result.expect_err("refused primitive call must fail");
            assert!(
                error.kind == ErrorKind::Resource || Some(error.kind) == original_kind,
                "{name}, request {ordinal}: {:?}",
                error.kind
            );
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(
                probe.references() >= before,
                "{name} lost inputs after refusal {ordinal}"
            );
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                loop {
                    let before = probe.references();
                    let done = probe.advance().unwrap();
                    assert!(before - probe.references() <= 64);
                    if done {
                        break;
                    }
                }
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn invoke_inputs_real_allocator_rejections_keep_arguments_and_recover() {
    use parrot_scheme_rust::test_support::InvokeInputProbe;
    const NAME: &str = "invoke_inputs_real_allocator_rejections_keep_arguments_and_recover";
    const CHILD: &str = "PARROT_SCHEME_INVOKE_INPUT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in 0..14 {
        let mut p = InvokeInputProbe::new(kind, 16).unwrap();
        let before = p.references();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let original = p.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        let original_kind = original.err().map(|e| e.kind);
        assert!(p.references() >= before);
        let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&total), "kind {kind}: {total} requests");
        p.recover().unwrap();
        for ordinal in 1..=total {
            eprintln!("invoke allocation probe: kind {kind}, request {ordinal}/{total}");
            let mut p = InvokeInputProbe::new(kind, 16).unwrap();
            let before = p.references();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = p.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            let error = result.expect_err("refused invocation must report failure");
            assert!(
                error.kind == ErrorKind::Resource || Some(error.kind) == original_kind,
                "kind {kind}, request {ordinal}: {:?}",
                error.kind
            );
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(
                p.references() >= before,
                "kind {kind}, request {ordinal} lost input"
            );
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(p);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                for round in 0..100000 {
                    let before = p.references();
                    let done = p.advance().unwrap();
                    assert!(before - p.references() <= 64);
                    if done {
                        break;
                    }
                    assert!(round < 99999);
                }
                p.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn dynamic_successor_real_allocator_priority_roots_retirement_and_drop() {
    use parrot_scheme_rust::test_support::DynamicSuccessorProbe;
    const NAME: &str = "dynamic_successor_real_allocator_priority_roots_retirement_and_drop";
    const CHILD: &str = "PARROT_SCHEME_DYNAMIC_SUCCESSOR_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["admit", "trace", "retire", "handoff", "drop"],
        );
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    fn drain(p: &mut DynamicSuccessorProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            let before = p.references();
            let done = p.advance()?;
            assert!(before - p.references() <= 64);
            if done {
                return Ok(());
            }
        }
        panic!("dynamic successor retirement stalled");
    }
    let stage = allocation_mode(&mode);
    if stage == "handoff" {
        let mut p = DynamicSuccessorProbe::new(true, false).unwrap();
        let before = p.references();
        reset(1);
        ACTIVE.store(true, Ordering::Relaxed);
        p.retire();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        assert_eq!(p.references(), before);
        ACTIVE.store(true, Ordering::Relaxed);
        drop(p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        return;
    }
    for transfer in [false, true] {
        let perform = |p: &mut DynamicSuccessorProbe| match stage {
            "trace" => p.trace(),
            "retire" => drain(p),
            _ => p.perform(),
        };
        let mut p = DynamicSuccessorProbe::new(transfer, false).unwrap();
        if stage == "retire" {
            p.retire();
        }
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = perform(&mut p);
        ACTIVE.store(false, Ordering::Relaxed);
        result.unwrap();
        let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..1024).contains(&count), "{stage}: {count}");
        if stage == "admit" || stage == "drop" {
            assert_eq!(count, if transfer { 3 } else { 2 });
        }
        drop(p);
        for ordinal in 1..=count {
            let mut p = DynamicSuccessorProbe::new(transfer, false).unwrap();
            if stage == "retire" {
                p.retire();
            }
            let before = p.references();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = perform(&mut p);
            ACTIVE.store(false, Ordering::Relaxed);
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            if stage != "retire" {
                assert_eq!(p.references(), before);
            }
            if stage == "admit" {
                let expected = if ordinal == 1 {
                    "Dynamic stack allocation failed"
                } else if transfer && ordinal == 2 {
                    "Continuation transfer allocation failed"
                } else {
                    "Control stack allocation failed"
                };
                if mode.ends_with(":persistent") {
                    assert!(error.message.is_empty() && LATER_DENIALS.load(Ordering::Relaxed) > 0);
                } else {
                    assert_eq!(error.message, expected);
                }
            }
            if stage == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(p);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                if stage == "trace" {
                    p.trace().unwrap();
                }
                if stage != "retire" {
                    p.retire();
                }
                drain(&mut p).unwrap();
                assert_eq!(p.references(), 1);
                p.recover().unwrap();
            }
        }
    }
    if stage == "admit" {
        let mut p = DynamicSuccessorProbe::new(true, true).unwrap();
        reset(1);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = p.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.unwrap_err();
        if mode.ends_with(":persistent") {
            assert!(error.message.is_empty() && LATER_DENIALS.load(Ordering::Relaxed) > 0);
        } else {
            assert_eq!(error.message, "Dynamic stack allocation failed");
        }
        // After lifting the allocator refusal, the later frame budget is the
        // next failure. The dynamic/target owners remain available for cleanup.
        assert_eq!(p.perform().unwrap_err().message, "Frame limit exceeded");
        p.retire();
        drain(&mut p).unwrap();
        p.recover().unwrap();
    }
}

#[cfg(feature = "test-support")]
#[test]
fn return_locals_real_allocator_failures_preserve_owners_and_recover() {
    use parrot_scheme_rust::test_support::ReturnLocalsProbe;
    const NAME: &str = "return_locals_real_allocator_failures_preserve_owners_and_recover";
    const CHILD: &str = "PARROT_SCHEME_RETURN_LOCALS_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    for kind in 0..5 {
        let mut p = ReturnLocalsProbe::new(kind).unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        let before = p.references();
        ACTIVE.store(true, Ordering::Relaxed);
        let original = p.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(p.references() >= before);
        assert_eq!(original.is_err(), kind < 2);
        let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            (1..32).contains(&total),
            "kind {kind} allocated {total} times"
        );
        p.recover().unwrap();
        for ordinal in 1..=total {
            let mut p = ReturnLocalsProbe::new(kind).unwrap();
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            let before = p.references();
            ACTIVE.store(true, Ordering::Relaxed);
            let failed = p.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(failed.is_err(), "kind {kind}, ordinal {ordinal}");
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(
                p.references() >= before,
                "kind {kind}, ordinal {ordinal} lost input ownership"
            );
            if allocation_mode(&mode) == "drop" {
                PRINT_ALLOCATION.store(0, Ordering::Relaxed);
                DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
                FAILED_BYTES.store(0, Ordering::Relaxed);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(p);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                for round in 0..100000 {
                    let before = p.references();
                    let done = p.advance().unwrap();
                    assert!(before - p.references() <= 64);
                    if done {
                        break;
                    }
                    assert!(round < 99999);
                }
                p.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn admission_real_allocator_rejection_retention_recovery_and_drop() {
    use parrot_scheme_rust::test_support::AdmissionRetirementProbe;
    const NAME: &str = "admission_real_allocator_rejection_retention_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_ADMISSION_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["frame", "dynamic", "bundle", "cleanup", "drop"],
        );
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    let persistent = mode.ends_with(":persistent");
    fn drain(p: &mut AdmissionRetirementProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            let before = p.references();
            let done = p.advance()?;
            assert!(before - p.references() <= 64);
            if done {
                return Ok(());
            }
        }
        panic!("admission cleanup stalled");
    }
    fn reject(p: &mut AdmissionRetirementProbe, persistent: bool) -> parrot_scheme_rust::Error {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PERSISTENT.store(persistent, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = p.admit();
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        error
    }
    let action = allocation_mode(&mode);
    if matches!(action, "frame" | "dynamic" | "bundle") {
        let (kind, message) = match action {
            "frame" => (0, "Control stack allocation failed"),
            "dynamic" => (1, "Dynamic stack allocation failed"),
            _ => (2, "Operand stack allocation failed"),
        };
        let mut p = AdmissionRetirementProbe::new(kind).unwrap();
        let before = p.references();
        let error = reject(&mut p, persistent);
        if !persistent {
            assert_eq!(error.message, message);
        }
        assert_eq!(p.references(), before);
        drain(&mut p).unwrap();
        assert_eq!(p.references(), 1);
        p.recover().unwrap();
        return;
    }
    // Calibrate every fallible retirement workspace allocation, then reject
    // each ordinal in both one-shot and persistent modes. No synthetic OOM.
    for kind in 0..=2 {
        let mut p = AdmissionRetirementProbe::new(kind).unwrap();
        reject(&mut p, persistent);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let calibrated = drain(&mut p);
        ACTIVE.store(false, Ordering::Relaxed);
        calibrated.unwrap();
        let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(total < 256);
        assert_eq!(total == 0, kind == 2);
        if total == 0 {
            p.recover().unwrap();
            let mut p = AdmissionRetirementProbe::new(kind).unwrap();
            reject(&mut p, persistent);
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            drop(p);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        }
        for ordinal in 1..=total {
            let mut p = AdmissionRetirementProbe::new(kind).unwrap();
            reject(&mut p, persistent);
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
            FAILED_BYTES.store(0, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let failed = drain(&mut p);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(failed.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(p.references() > 1);
            if action == "drop" {
                PRINT_ALLOCATION.store(0, Ordering::Relaxed);
                DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
                FAILED_BYTES.store(0, Ordering::Relaxed);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(p);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                drain(&mut p).unwrap();
                assert_eq!(p.references(), 1);
                p.recover().unwrap();
            }
        }
    }
}

#[test]
fn vm_control_storage_initial_refusal_is_recoverable() {
    const NAME: &str = "vm_control_storage_initial_refusal_is_recoverable";
    const CHILD: &str = "PARROT_SCHEME_CONTROL_STATE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["storage"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    drop(Vm::new(Default::default()).unwrap());
    THRESHOLD.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let refused = Vm::new(Default::default());
    ACTIVE.store(false, Ordering::Relaxed);
    let error = refused
        .err()
        .expect("control state refusal must return an error");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    if !persistent {
        assert_eq!(error.message, "VM control state allocation failed");
    }
    PERSISTENT.store(false, Ordering::Relaxed);
    let mut vm = Vm::new(Default::default()).unwrap();
    assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    vm.try_collect_garbage().unwrap();
}

#[test]
fn shared_continuation_and_root_scan_allocations_recover_without_changing_saved_frames() {
    const NAME: &str =
        "shared_continuation_and_root_scan_allocations_recover_without_changing_saved_frames";
    const CHILD: &str = "PARROT_SCHEME_CONTINUATION_ROOT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["capture", "scan"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    if allocation_mode(&mode) == "capture" {
        let mut saw_shared = false;
        check_call_recovery_observing(
            "call-with-current-continuation",
            "(define result 'old)",
            "(set! result (call/cc (lambda (k) 42)))",
            "(eq? result 'old)",
            "(= result 42)",
            |error| {
                saw_shared |= error.message == "Shared continuation allocation failed";
            },
        );
        if !persistent {
            assert!(saw_shared, "shared publication was not refused");
        }
        return;
    }
    fn setup() -> Vm {
        let mut vm = Vm::default();
        vm.eval(
            "(define saved #f) (define result 0)
          (define (descend n) (if (= n 0) (call/cc (lambda (k) (set! saved k) 0))
                                (+ 1 (descend (- n 1)))))
          (set! result (descend 96))",
        )
        .unwrap();
        vm
    }
    let mut vm = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibration = vm.try_collect_garbage();
    ACTIVE.store(false, Ordering::Relaxed);
    calibration.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    let mut sites = [false; 5];
    for ordinal in 1..=total {
        let mut vm = setup();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.try_collect_garbage();
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.expect_err("every root workspace allocation must be fallible");
        assert_eq!(error.kind, ErrorKind::Resource, "ordinal {ordinal}");
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        match error.message.as_str() {
            "Continuation root page allocation failed" => sites[0] = true,
            "Continuation root cursor allocation failed" => sites[1] = true,
            "Continuation root stack allocation failed" => sites[2] = true,
            "GC code marks allocation failed" => sites[3] = true,
            "GC trace workspace allocation failed" => sites[4] = true,
            _ => {}
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["96"]);
        vm.eval("(saved 1)").unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["97"]);
        vm.try_collect_garbage().unwrap();
        vm.eval("(saved 2)").unwrap();
        assert_eq!(vm.eval("result").unwrap().values, ["98"]);
    }
    if !persistent {
        assert_eq!(sites, [true; 5]);
    }
}

#[test]
fn syntax_collection_recovers_from_each_cursor_allocation_refusal() {
    const NAME: &str = "syntax_collection_recovers_from_each_cursor_allocation_refusal";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_ROOT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["all"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    PERSISTENT.store(persistent, Ordering::Relaxed);
    fn setup() -> Vm {
        let mut vm = Vm::default();
        let nested = format!("{}(1 2 3){}", "(".repeat(96), ")".repeat(96));
        vm.eval(&format!(
            "(define retained (datum->syntax #'here '{nested}))"
        ))
        .unwrap();
        vm
    }
    let mut vm = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibration = vm.try_collect_garbage();
    ACTIVE.store(false, Ordering::Relaxed);
    calibration.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total >= 3);
    let mut sites = [false; 3];
    let mut stack_sites = 0;
    for ordinal in 1..=total {
        let mut vm = setup();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.try_collect_garbage();
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.expect_err("every collection workspace allocation must be fallible");
        assert_eq!(error.kind, ErrorKind::Resource, "ordinal {ordinal}");
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        match error.message.as_str() {
            "Syntax root page allocation failed" => sites[0] = true,
            "Syntax root cursor allocation failed" => sites[1] = true,
            "Syntax root stack allocation failed" => {
                sites[2] = true;
                stack_sites += 1;
            }
            _ => {}
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(do ((v (syntax->datum retained) (car v)) (i 0 (+ i 1))) ((= i 96) v))")
                .unwrap()
                .values,
            ["(1 2 3)"]
        );
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
    if !persistent {
        assert_eq!(sites, [true; 3], "missing cursor allocation sites");
        assert!(
            stack_sites >= 3,
            "initial and resumed stack growth must be refused"
        );
    }
}

#[test]
fn compiler_bytecode_growth_failure_keeps_the_session_usable() {
    const NAME: &str = "compiler_bytecode_growth_failure_keeps_the_session_usable";
    const CHILD: &str = "PARROT_SCHEME_COMPILER_BYTECODE_GROWTH";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["bytecode"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "bytecode");
    // 40 个操作数迫使指令数组经历多次扩容；位置和词法深度数组同步增长。
    let source = format!("(set! staged (list {}))", "(+ 1 2) ".repeat(40));
    let mut vm = Vm::default();
    vm.eval("(define staged 'old)").unwrap();
    limit_injection_to_current_thread();
    // 只拒绝编译期增长，尺寸取实测的第二次扩容档位。
    EXACT_BYTES.store(8192, Ordering::Relaxed);
    THRESHOLD.store(8192, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm
        .prepare_named("growth.ss", &source)
        .and_then(|s| s.start());
    ACTIVE.store(false, Ordering::Relaxed);
    let error = match result {
        Ok(()) => panic!("expected bytecode growth to be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    if !PERSISTENT.load(Ordering::Relaxed) {
        assert_eq!(error.message, "Cannot grow compiled bytecode");
    }
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 8192);
    check_diagnostic(&error, None);
    // 原 VM 仍可读取旧绑定，解除注入后同一程序可以编译并求值。
    EXACT_BYTES.store(0, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    PERSISTENT.store(false, Ordering::Relaxed);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("staged").unwrap().values, ["old"]);
    vm.eval(&source).unwrap();
    assert_eq!(vm.eval("(length staged)").unwrap().values, ["40"]);
    assert_eq!(
        vm.eval("(map (lambda (x) x) staged)").unwrap().values,
        ["(3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3)"]
    );
}

#[test]
fn compiler_function_table_failure_keeps_the_session_usable() {
    const NAME: &str = "compiler_function_table_failure_keeps_the_session_usable";
    const CHILD: &str = "PARROT_SCHEME_COMPILER_FUNCTION_TABLE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_container_children(NAME, CHILD, &["functions"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "functions");
    let source = "(define (g a b c d e) (lambda (f) (+ a b c d e f))) (define h (g 1 2 3 4 5))";
    let mut vm = Vm::default();
    vm.eval("(define keep 1)").unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(176, Ordering::Relaxed);
    THRESHOLD.store(176, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm
        .prepare_named("function-table.ss", source)
        .and_then(|s| s.start());
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.expect_err("compiler function-table allocation should fail");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.message, "Cannot allocate compiler function table");
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 176);
    EXACT_BYTES.store(0, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("keep").unwrap().values, ["1"]);
    vm.eval(source).unwrap();
    assert_eq!(vm.eval("(procedure? h)").unwrap().values, ["#t"]);
}

#[test]
fn native_callback_and_contract_publication_report_resource() {
    use parrot_scheme_rust::host_contract::{Declaration, Effect, HostFunctionSpec, ThreadPolicy};

    const NAME: &str = "native_callback_and_contract_publication_report_resource";
    const CHILD: &str = "PARROT_SCHEME_NATIVE_PUBLICATION_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["callback", "spec"]);
        return;
    };
    let mode = allocation_mode(&mode);
    assert!(matches!(mode, "callback" | "spec"));
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.eval("(define saved 41)").unwrap();
    let spec = HostFunctionSpec::new(Declaration {
        capability: "probe.call".into(),
        effect: Effect::Pure,
        thread: ThreadPolicy::Owner,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![],
        cost_units: 1,
        maximum_wait: core::time::Duration::from_secs(1),
    })
    .unwrap();

    ACTIVE.store(true, Ordering::Relaxed);
    THRESHOLD.store(1, Ordering::Relaxed);
    let failure = match mode {
        "callback" => match NativeFunction::new(0, 0, |_, _| Ok(Vec::new())) {
            Ok(_) => panic!("native callback allocation must be refused"),
            Err(error) => error,
        },
        "spec" => match spec.synchronous(|_, _| Ok(()), |_, _| Ok(Vec::new())) {
            Ok(_) => panic!("host function specification allocation must be refused"),
            Err(error) => error,
        },
        _ => unreachable!(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    assert_eq!(failure.kind, ErrorKind::Resource);
    check_diagnostic(&failure, None);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);

    let function = NativeFunction::new(0, 0, |context, _| Ok(vec![context.integer(42)?])).unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "native publication",
            vec![1],
            BTreeMap::from([("answer".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        vm.eval("(import (native publication)) (answer)")
            .unwrap()
            .values,
        ["42"]
    );
    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
}

#[test]
#[cfg(feature = "std")]
fn managed_scope_publication_reports_resource() {
    use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
    use parrot_scheme_rust::host_execution::ManagedScope;
    use parrot_scheme_rust::host_registry::{Binding, HostAuthority, HostIdentity, HostRegistry};
    use parrot_scheme_rust::{Clock, Engine, Fiber, Result as SchemeResult};
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    struct ClockZero;
    impl Clock for ClockZero {
        fn now(&self) -> u64 {
            0
        }
    }
    struct KnownBinding(Arc<Binding>);
    impl BindingFactory for KnownBinding {
        fn open(&self, _fiber: &Fiber) -> SchemeResult<Arc<Binding>> {
            Ok(self.0.clone())
        }
    }

    const NAME: &str = "managed_scope_publication_reports_resource";
    const CHILD: &str = "PARROT_SCHEME_MANAGED_SCOPE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["callbacks", "binding-owner"]);
        return;
    };
    assert!(matches!(
        allocation_mode(&mode),
        "callbacks" | "binding-owner"
    ));
    limit_injection_to_current_thread();
    let failure = if mode == "callbacks" {
        let retained = String::from("retained managed callback");
        ACTIVE.store(true, Ordering::Relaxed);
        THRESHOLD.store(1, Ordering::Relaxed);
        match ManagedScope::try_new(
            move || {
                let _ = &retained;
                Ok(())
            },
            |_| Ok(()),
        ) {
            Ok(_) => panic!("managed callback publication must be refused"),
            Err(error) => error,
        }
    } else {
        let mut engine = Engine::default();
        let fiber = engine.start("42").unwrap();
        let registry = HostRegistry::new(|| false);
        let identity = HostIdentity::for_execution(
            &fiber.execution_identity().unwrap(),
            "task".into(),
            "attempt".into(),
            1,
        )
        .unwrap();
        let authority = HostAuthority::new(
            identity,
            "trace".into(),
            BTreeSet::new(),
            10,
            Duration::from_secs(5),
            Arc::new(ClockZero),
        )
        .unwrap();
        let binding = Arc::new(registry.bind(&fiber, authority).unwrap());
        let plan = HostBindings::new(vec![Arc::new(KnownBinding(binding))]).unwrap();
        let scope = plan.open(&fiber, || false).unwrap();
        ACTIVE.store(true, Ordering::Relaxed);
        THRESHOLD.store(1, Ordering::Relaxed);
        match scope.try_into_managed() {
            Ok(_) => panic!("managed binding owner publication must be refused"),
            Err(error) => error,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    assert_eq!(failure.kind, ErrorKind::Resource);
    check_diagnostic(&failure, None);

    let scope = ManagedScope::try_new(|| Ok(()), |_| Ok(())).unwrap();
    drop(scope);
}

#[test]
#[cfg(feature = "std")]
fn managed_host_gate_publication_reports_resource() {
    use parrot_scheme_rust::host_execution::{HostExecution, ManagedScope};
    use parrot_scheme_rust::{EngineConfig, SchemeExecutor};
    use std::time::Duration;

    const NAME: &str = "managed_host_gate_publication_reports_resource";
    const CHILD: &str = "PARROT_SCHEME_MANAGED_HOST_GATE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["gate"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "gate");
    let executor = SchemeExecutor::new(EngineConfig::default(), 4, 1, 31).unwrap();
    let source = String::from("42");
    let arguments = vec![String::from("gate.ss")];
    let failure_arguments = arguments.clone();
    limit_injection_to_current_thread();
    ACTIVE.store(true, Ordering::Relaxed);
    THRESHOLD.store(1, Ordering::Relaxed);
    let failure = match HostExecution::submit_managed(
        &executor,
        &source,
        1_000_000,
        failure_arguments,
        |_, _| panic!("gate allocation failure must precede enrollment"),
    ) {
        Ok(_) => panic!("managed host gate allocation must be refused"),
        Err(error) => error,
    };
    ACTIVE.store(false, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    assert_eq!(failure.kind, ErrorKind::Resource);
    check_diagnostic(&failure, None);

    let handle = HostExecution::submit_managed(&executor, &source, 1_000_000, arguments, |_, _| {
        ManagedScope::try_new(|| Ok(()), |_| Ok(()))
    })
    .unwrap();
    assert_eq!(handle.wait(Duration::from_secs(5)).unwrap().values, ["42"]);
    handle.close().unwrap();
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
}

#[test]
fn compiler_runtime_dotted_tail_failure_keeps_the_session_usable() {
    const NAME: &str = "compiler_runtime_dotted_tail_failure_keeps_the_session_usable";
    const CHILD: &str = "PARROT_SCHEME_COMPILER_RUNTIME_TAIL";
    let Ok(mode) = std::env::var(CHILD) else {
        // case 的子句和内层列表都精确预留元素，随后才申请点对尾部。
        // 下方继续验证单次拒绝的精确诊断，防止误中元素缓冲区。
        let modes = if cfg!(feature = "std") {
            ["tail:22", "tail-persistent:22"]
        } else {
            ["tail:21", "tail-persistent:21"]
        };
        run_container_children(NAME, CHILD, &modes);
        return;
    };
    let (kind, skip) = mode.split_once(':').unwrap_or((mode.as_str(), "0"));
    let persistent = kind == "tail-persistent";
    assert!(matches!(kind, "tail" | "tail-persistent"));
    let mut vm = Vm::default();
    vm.eval("(define keep 41)").unwrap();
    limit_injection_to_current_thread();
    let boxed = std::mem::size_of::<parrot_scheme_rust::Datum>();
    EXACT_BYTES.store(boxed, Ordering::Relaxed);
    THRESHOLD.store(boxed, Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(skip.parse().unwrap(), Ordering::Relaxed);
    EXACT_SEEN.store(0, Ordering::Relaxed);
    PERSISTENT.store(persistent, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.eval("(case 1 (((1 . 2)) 42) (else 0))");
    ACTIVE.store(false, Ordering::Relaxed);
    PERSISTENT.store(false, Ordering::Relaxed);
    let error = match result {
        Ok(value) => panic!(
            "runtime dotted-tail allocation should fail; exact-seen={} value={value:?}",
            EXACT_SEEN.load(Ordering::Relaxed)
        ),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Resource);
    println!(
        "runtime-tail exact-seen={} failed-bytes={}",
        EXACT_SEEN.load(Ordering::Relaxed),
        FAILED_BYTES.load(Ordering::Relaxed)
    );
    if !persistent {
        assert_eq!(error.message, "Cannot allocate runtime list tail");
    }
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), boxed);
    EXACT_BYTES.store(0, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(0, Ordering::Relaxed);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ keep 1)").unwrap().values, ["42"]);
    assert_eq!(
        vm.eval("(case 1 (((1 . 2)) 42) (else 0))").unwrap().values,
        ["0"]
    );
}

#[test]
fn failed_reader_assembly_preserves_large_children_for_sliced_release() {
    use std::num::NonZeroUsize;
    const NAME: &str = "failed_reader_assembly_preserves_large_children_for_sliced_release";
    const CHILD: &str = "PARROT_SCHEME_READER_ASSEMBLY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["quote", "tail", "list"]);
        return;
    };
    let (opening, closing, prefix) = match allocation_mode(&mode) {
        "quote" => ("'(", ")", 2),
        "tail" => ("(x . (", "))", 4),
        "list" => ("(#t #t #t #t (", "))", 6),
        _ => unreachable!(),
    };
    const WIDTH: usize = 2048;
    let text = format!(
        "(set! retained 0) {opening}{}{closing}",
        "#t ".repeat(WIDTH)
    );
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define retained 41)").unwrap();
    let mut sub = vm.prepare_named("assembly.ss", &text).unwrap();
    // 前五步读完 set!；留最后一个子项的复制和父容器装配给下一片。
    let steps = NonZeroUsize::new(5 + prefix + 2 * WIDTH).unwrap();
    assert!(sub.read_slice(steps).unwrap().is_pending());
    ACTIVE.store(true, Ordering::Relaxed);
    let result = sub.read_slice(NonZeroUsize::MIN);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    let mut calls = 0;
    while sub
        .discard_slice(NonZeroUsize::new(64).unwrap())
        .is_pending()
    {
        calls += 1;
    }
    // 原值、位置值副本及子位置节点都应进入回收，任一大块提前丢弃都会少整批节点。
    assert!(calls >= 3 * WIDTH / 64);
    drop(sub);
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}
#[test]
fn structural_equality_recovers_when_the_seen_table_cannot_grow() {
    const NAME: &str = "structural_equality_recovers_when_the_seen_table_cannot_grow";
    const CHILD: &str = "PARROT_SCHEME_EQUAL_GROWTH";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["seen", "nodes", "index"]);
        return;
    };
    limit_injection_to_current_thread();
    let exact = match allocation_mode(&mode) {
        "seen" => None,
        "nodes" => Some(1024 * std::mem::size_of::<(usize, usize, u8)>()),
        "index" => {
            // Measure this target's hash index layout, not a 64-bit constant.
            let mut index = hashbrown::HashTable::<usize>::new();
            RECORD_COUNT.store(0, Ordering::Relaxed);
            RECORD_THRESHOLD.store(800 * std::mem::size_of::<usize>(), Ordering::Relaxed);
            RECORD_ACTIVE.store(true, Ordering::Relaxed);
            index.try_reserve(800, |&i| i as u64).unwrap();
            RECORD_ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(RECORD_COUNT.load(Ordering::Relaxed), 1);
            Some(RECORD_LAST.load(Ordering::Relaxed))
        }
        _ => panic!("unknown equality allocation target"),
    };
    let mut vm = Vm::default();
    vm.eval("(define (copy) (vector->list (make-vector 780 #t))) (define a (copy)) (define b (copy)) (define result 'old)").unwrap();
    let program = "(set! result (equal? a b))";
    vm.start(program).unwrap();
    // A flat list keeps the pending edge stack small while its equivalence table grows.
    const TABLE_GROWTH: usize = 8 * 1024;
    EXACT_BYTES.store(exact.unwrap_or(0), Ordering::Relaxed);
    THRESHOLD.store(exact.unwrap_or(TABLE_GROWTH), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = loop {
        match vm.run_slice(1) {
            Ok(parrot_scheme_rust::RunState::Yielded) => (),
            Err(error) => break error,
            _ => panic!("expected comparison workspace failure"),
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    if let Some(exact) = exact {
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), exact);
    } else {
        assert!(FAILED_BYTES.load(Ordering::Relaxed) >= TABLE_GROWTH);
    }
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Equality workspace allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("result").unwrap().values, ["old"]);
    vm.eval(program).unwrap();
    assert_eq!(vm.eval("result").unwrap().values, ["#t"]);
}
#[test]
fn reader_can_retry_after_resource_ledger_allocation_fails() {
    use parrot_scheme_rust::{Cancellation, DatumReader, Limits};
    const NAME: &str = "reader_can_retry_after_resource_ledger_allocation_fails";
    const CHILD: &str = "PARROT_SCHEME_LEDGER_INIT";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["reader"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "reader");
    let name = "input.ss".to_owned();
    let cancel = Cancellation::default();
    let limits = Limits::default();
    ACTIVE.store(true, Ordering::Relaxed);
    let result = DatumReader::with_resources(name, "42", limits, cancel.clone());
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.err().expect("resource ledger allocation must fail");
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Resource ledger allocation failed"));
    let mut reader =
        DatumReader::with_resources("input.ss", "42", Limits::default(), cancel).unwrap();
    assert_eq!(
        reader.read_next().unwrap().unwrap().value,
        Datum::Number(parrot_scheme_rust::Number::integer(42))
    );
    assert!(reader.read_next().unwrap().is_none());
}

#[test]
fn budget_errors_survive_diagnostic_allocation_failure() {
    const NAME: &str = "budget_errors_survive_diagnostic_allocation_failure";
    const CHILD: &str = "PARROT_SCHEME_BUDGET_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["allocation", "work", "invalid"]);
        return;
    };
    let kind = allocation_mode(&mode);
    if kind == "invalid" {
        let limits = parrot_scheme_rust::ResourceLimits {
            allocation_bytes: 0,
            ..Default::default()
        };
        ACTIVE.store(true, Ordering::Relaxed);
        let result = limits.validate();
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Range);
        assert!(error.message.is_empty());
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        return;
    }
    let allocation = kind == "allocation";
    let function = NativeFunction::new(0, 0, move |context, _| {
        let before = context.resources();
        ACTIVE.store(true, Ordering::Relaxed);
        let result = if allocation {
            context.reserve_allocation(u64::MAX)
        } else {
            context.charge_work(u64::MAX)
        };
        assert_eq!(context.resources(), before);
        Err(result.unwrap_err())
    })
    .unwrap();
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "quota probe",
            vec![1],
            BTreeMap::from([("exhaust".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    vm.eval("(import (rnrs) (quota probe)) (define saved 41)")
        .unwrap();
    let result = vm.eval("(set! saved (exhaust))");
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.is_empty());
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
}

#[test]
fn reader_reuses_peculiar_tokens_and_delimiter_characters() {
    use parrot_scheme_rust::{Limits, read};
    const NAME: &str = "reader_reuses_peculiar_tokens_and_delimiter_characters";
    const CHILD: &str = "PARROT_SCHEME_READER_TOKEN_OWNERSHIP";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["plus", "minus", "ellipsis", "paren", "space", "unicode"],
        );
        return;
    };
    let (input, bytes, expected) = match allocation_mode(&mode) {
        "plus" => ("+", 1, Datum::Symbol("+".into())),
        "minus" => ("-", 1, Datum::Symbol("-".into())),
        "ellipsis" => ("...", 3, Datum::Symbol("...".into())),
        "paren" => (r"#\)", 1, Datum::Character(')')),
        "space" => (r"#\ ", 1, Datum::Character(' ')),
        "unicode" => ("#\\\u{2003}", 3, Datum::Character('\u{2003}')),
        _ => unreachable!(),
    };
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let forms = read(input, &Limits::default());
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(forms.unwrap(), [expected]);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
}

#[test]
fn vm_keeps_bindings_after_reader_token_growth_fails() {
    const NAME: &str = "vm_keeps_bindings_after_reader_token_growth_fails";
    const CHILD: &str = "PARROT_SCHEME_VM_TOKEN_GROWTH";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["growth"]);
        return;
    };
    allocation_mode(&mode);
    let mut vm = Vm::default();
    vm.eval("(define saved 41)").unwrap();
    let name = "x".repeat(8192);
    let source = format!("(set! saved (symbol->string '{name}))");
    EXACT_BYTES.store(8192, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.eval(&source);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 8192);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Reader text allocation failed"));
    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
    vm.eval(&source).unwrap();
    assert_eq!(vm.eval("(string-length saved)").unwrap().values, ["8192"]);
}

#[test]
fn pair_write_rejects_containers_without_copying_their_payload() {
    const NAME: &str = "pair_write_rejects_containers_without_copying_their_payload";
    const CHILD: &str = "PARROT_SCHEME_PAIR_WRITE_ALLOCATION_COUNT";
    let Ok(field) = std::env::var(CHILD) else {
        run_container_children(NAME, CHILD, &["car", "cdr"]);
        return;
    };
    let mut vm = Vm::default();
    let value = vm.eval("#t").unwrap().objects.remove(0);
    for constructor in ["make-vector", "make-string", "make-bytevector"] {
        let mut counts = Vec::new();
        for size in [0, 4096] {
            let target = vm
                .eval(&format!("({constructor} {size})"))
                .unwrap()
                .objects
                .remove(0);
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = match field.as_str() {
                "car" => vm.set_pair_car(&target, &value),
                "cdr" => vm.set_pair_cdr(&target, &value),
                _ => unreachable!(),
            };
            ACTIVE.store(false, Ordering::Relaxed);
            let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
            let error = result.unwrap_err();
            assert_eq!(
                (error.kind, error.message.as_str()),
                (ErrorKind::Type, "Expected pair")
            );
            counts.push(count);
        }
        assert_eq!(
            counts[1], counts[0],
            "{constructor} payload copied for {field}"
        );
    }
}

#[test]
fn pair_write_keeps_type_and_immutability_errors_when_diagnostics_are_full() {
    const NAME: &str = "pair_write_keeps_type_and_immutability_errors_when_diagnostics_are_full";
    const CHILD: &str = "PARROT_SCHEME_PAIR_WRITE_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["type/car", "type/cdr", "immutable/car", "immutable/cdr"],
        );
        return;
    };
    let (kind, field) = allocation_mode(&mode).split_once('/').unwrap();
    let (input, expected_kind, text) = match kind {
        "type" => ("(vector 17)", ErrorKind::Type, "Expected pair"),
        "immutable" => ("'(17)", ErrorKind::Assertion, "Immutable pair"),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    let target = vm.eval(input).unwrap().objects.remove(0);
    let expected = vm.write_value(&target).unwrap();
    let value = vm.eval("'replacement").unwrap().objects.remove(0);
    EXACT_BYTES.store(text.len(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let operation = if field == "car" {
        vm.set_pair_car(&target, &value)
    } else {
        vm.set_pair_cdr(&target, &value)
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), text.len());
    let error = operation.unwrap_err();
    assert_eq!(error.kind, expected_kind);
    assert!(error.message.is_empty());
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.write_value(&target).unwrap(), expected);
    let mutable = vm.eval("(cons #f #f)").unwrap().objects.remove(0);
    vm.set_pair_car(&mutable, &value).unwrap();
    vm.set_pair_cdr(&mutable, &value).unwrap();
    assert_eq!(
        vm.write_value(&mutable).unwrap(),
        "(replacement . replacement)"
    );
}

#[test]
fn oversized_list_is_rejected_before_allocating_the_vector() {
    use parrot_scheme_rust::RunState;
    const NAME: &str = "oversized_list_is_rejected_before_allocating_the_vector";
    const CHILD: &str = "PARROT_SCHEME_LIST_PREFLIGHT";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        return;
    }
    let mut vm = Vm::default();
    vm.eval("(define xs (cons 0 (cons 0 (vector->list (make-vector 1048575 0)))))")
        .unwrap();
    vm.start("(guard (c ((implementation-restriction-violation? c) 'limit)) (list->vector xs))")
        .unwrap();
    while vm.debug_event().procedure != "list->vector" {
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    THRESHOLD.store(64 * 1024, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(1024) {
            Ok(RunState::Yielded) => (),
            outcome => break outcome,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let RunState::Complete(output) = result.unwrap() else {
        panic!("list conversion did not complete");
    };
    assert_eq!(output.values, ["limit"]);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert_eq!(vm.eval("(length xs)").unwrap().values, ["1048577"]);
}

#[test]
fn list_workspace_failure_keeps_the_binding_and_allows_retry() {
    use parrot_scheme_rust::RunState;
    const CHILD: &str = "PARROT_SCHEME_LIST_WORKSPACE_OOM";
    const NAME: &str = "list_workspace_failure_keeps_the_binding_and_allows_retry";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["initial", "growth"]);
        return;
    };
    let threshold = match allocation_mode(&mode) {
        "initial" => 64,
        "growth" => 4096,
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval(
        "(define xs (let loop ((n 513) (p '())) (if (zero? n) p (loop (- n 1) (cons n p)))))
             (define result 'old)",
    )
    .unwrap();
    vm.start("(set! result (list->vector xs))").unwrap();
    while vm.debug_event().procedure != "list->vector" {
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    THRESHOLD.store(threshold, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(std::mem::align_of::<usize>(), Ordering::Relaxed);
    // The vector buffer is reserved once the last input slice has been validated.
    let mut slices = 0;
    let failure = loop {
        assert_eq!(vm.debug_event().procedure, "list->vector");
        assert!(slices < 513, "no allocation failure during list traversal");
        slices += 1;
        ACTIVE.store(true, Ordering::Relaxed);
        let response = vm.run_slice(1);
        ACTIVE.store(false, Ordering::Relaxed);
        match response {
            Err(error) => break error,
            Ok(RunState::Yielded) => {}
            Ok(_) => panic!("conversion finished without reaching the allocation threshold"),
        }
    };
    assert!(FAILED_BYTES.load(Ordering::Relaxed) >= threshold);
    assert_eq!(failure.kind, ErrorKind::Resource);
    check_diagnostic(&failure, Some("List workspace allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(list result (car xs) (length xs))")
            .unwrap()
            .values,
        ["(old 1 513)"]
    );
    assert_eq!(
        vm.eval("(set! result (list->vector xs)) (vector-length result)")
            .unwrap()
            .values,
        ["513"]
    );
}

#[test]
fn expansion_close_allocation_failure_preserves_both_capture_prefixes() {
    const CHILD: &str = "PARROT_SCHEME_EXPANSION_CLOSE_OOM";
    const NAME: &str = "expansion_close_allocation_failure_preserves_both_capture_prefixes";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["out", "err"]);
        return;
    };
    let port = match allocation_mode(&mode) {
        "out" => "current-output-port",
        "err" => "current-error-port",
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    let source = format!(
        "(import (for (rnrs) run expand))
         (define-syntax m (lambda (s) (put-u8 (standard-output-port) 228)
             (put-u8 (standard-error-port) 228) #'0))
         (m) (put-string ({port}) (make-string 4096 #\\a)) 42"
    );
    let before = vm.eval(&source).unwrap();
    assert_eq!(before.output.len() + before.error_output.len(), 4096);
    EXACT_BYTES.store(8192, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let closed = vm.close_interaction();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 8192);
    let error = closed.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Expansion output allocation failed"));
    assert_eq!(vm.captured_output(), before.output);
    vm.close_interaction().unwrap();
    assert_eq!(vm.captured_output(), before.output);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn source_snapshot_and_index_allocation_failures_preserve_public_entry_points() {
    use parrot_scheme_rust::{Cancellation, CompilationInspector, DatumReader, Limits};
    const CHILD: &str = "PARROT_SCHEME_SOURCE_OOM_CHILD";
    const NAME: &str = "source_snapshot_and_index_allocation_failures_preserve_public_entry_points";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "text/reader",
                "index/reader",
                "text/utf8",
                "index/utf8",
                "text/vm",
                "index/vm",
                "text/inspect",
                "index/inspect",
                "text/disassemble",
                "index/disassemble",
            ],
        );
        return;
    };
    let (allocation, entry) = allocation_mode(&mode).split_once('/').unwrap();
    let mut vm = Vm::default();
    let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    let source = format!("{}(+ 3 4)", " ".repeat(4099));
    let libraries = BTreeMap::new();
    let mut submit = || match entry {
        "reader" => DatumReader::new("source.ss", &source, Limits::default())?
            .read_all()
            .map(|_| ()),
        "utf8" => DatumReader::from_utf8("source.ss", source.as_bytes(), Limits::default())?
            .read_all()
            .map(|_| ()),
        "vm" => vm
            .eval_named("source.ss", &source)
            .map(|v| assert_eq!(v.values, ["7"])),
        "inspect" => CompilationInspector::inspect(
            "source.ss",
            &source,
            &libraries,
            Limits::default(),
            Cancellation::default(),
        )
        .map(|_| ()),
        "disassemble" => CompilationInspector::disassemble(
            "source.ss",
            &source,
            &libraries,
            Limits::default(),
            Cancellation::default(),
        )
        .map(|v| assert!(!v.bytecode().is_empty())),
        _ => unreachable!(),
    };
    let (bytes, diagnostic) = match allocation {
        "text" => (source.len(), "Cannot allocate source text"),
        "index" => {
            // A position block holds two usize positions and two u64 bitmaps.
            let block_size = core::mem::size_of::<(usize, usize, u64, u64)>();
            (
                source.len().div_ceil(64) * block_size,
                "Cannot allocate source position index",
            )
        }
        _ => unreachable!(),
    };
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let attempt = submit();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some(diagnostic));
    submit().unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
}

#[test]
fn continuation_handler_growth_failure_leaves_the_vm_reusable() {
    const CHILD: &str = "PARROT_SCHEME_HANDLER_GROWTH_CHILD";
    const NAME: &str = "continuation_handler_growth_failure_leaves_the_vm_reusable";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["restore"]);
        return;
    };
    allocation_mode(&mode);
    let mut vm = Vm::default();
    let armed = AtomicBool::new(false);
    vm.register("arm-handlers", move |_| {
        if !armed.swap(true, Ordering::Relaxed) {
            // Reentry keeps one wind and restores 33 handlers. Other snapshots
            // hold 33 handlers or all 35 dynamic extents.
            PAYLOAD_MULTIPLE.store(34, Ordering::Relaxed);
            THRESHOLD.store(34 * 32, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    let program = "(dynamic-wind (lambda () #t)
        (lambda ()
          (let ((resume #f))
            (let ((where
                    (call/cc (lambda (leave)
                      (let loop ((n 33))
                        (if (= n 0)
                            (dynamic-wind (lambda () #t)
                              (lambda () (call/cc (lambda (k) (set! resume k) (leave 'away))))
                              (lambda () #t))
                            (with-exception-handler (lambda (e) 'handled)
                              (lambda () (loop (- n 1))))))
                      'done))))
              (if (eq? where 'away) (begin (arm-handlers) (resume 'back)) where))))
        (lambda () #t))";
    let result = vm.eval(program);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0, "{error:?}");
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Dynamic stack allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
    assert_eq!(vm.eval(program).unwrap().values, ["done"]);
}

#[test]
fn transformer_capture_reports_allocation_failure_and_preserves_the_session() {
    const CHILD: &str = "PARROT_SCHEME_TRANSFORMER_CAPTURE_CHILD";
    const NAME: &str = "transformer_capture_reports_allocation_failure_and_preserves_the_session";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["output", "error"]);
        return;
    };
    let port = match allocation_mode(&mode) {
        "output" => "current-output-port",
        "error" => "current-error-port",
        _ => unreachable!(),
    };
    let other = if port == "current-output-port" {
        "current-error-port"
    } else {
        "current-output-port"
    };
    let armed = AtomicBool::new(false);
    let injection = NativeFunction::new(0, 0, move |_, _| {
        if !armed.swap(true, Ordering::Relaxed) {
            EXACT_BYTES.store(4102, Ordering::Relaxed);
            PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(Vec::new())
    })
    .unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "capture probe",
            vec![1],
            BTreeMap::from([("arm".into(), injection)]),
        )
        .unwrap(),
    )
    .unwrap();
    let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    let program = format!(
        "(import (for (rnrs) run expand) (for (capture probe) expand))
         (define-syntax prefix (lambda (x)
           (put-string (current-output-port) \"ABC\")
           (put-string (current-error-port) \"XYZ\") #'0))
         (define-syntax produce (lambda (x)
           (put-string ({other}) \"side\")
           (put-string ({port}) (make-string 4099 #\\a))
           (arm) #'7))
         (begin (prefix) (produce))"
    );
    let result = vm.eval(&program);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 4102, "{error:?}");
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Expansion output allocation failed"));
    assert_eq!(vm.captured_output(), "ABC");
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
    let retry = vm.eval(&program).unwrap();
    assert_eq!(retry.values, ["7"]);
    let text = "a".repeat(4099);
    if port == "current-output-port" {
        assert_eq!(retry.output, format!("ABC{text}"));
        assert_eq!(retry.error_output, "XYZside");
    } else {
        assert_eq!(retry.output, "ABCside");
        assert_eq!(retry.error_output, format!("XYZ{text}"));
    }
}

#[test]
fn host_writer_recovers_at_each_workspace_or_output_allocation() {
    const CHILD: &str = "PARROT_SCHEME_WRITER_CHILD";
    const NAME: &str = "host_writer_recovers_at_each_workspace_or_output_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "wide",
                "cycle",
                "deep",
                "shared",
                "escaped",
                "host",
                "integer",
                "fraction",
                "complex",
                "zero",
                "infinity",
                "nan",
                "tenth",
                "many-digits",
                "smallest-subnormal",
                "largest-finite",
                "finite-complex",
            ],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    let mut vm = Vm::default();
    let old = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    let root = if kind == "host" {
        let ty = HostType::<usize>::new("writer.probe").unwrap();
        vm.import_reference(ty.wrap(7).unwrap()).unwrap()
    } else {
        let source = match kind {
            "wide" => "(make-vector 8193 #t)",
            "cycle" => "(let ((v (vector #f))) (vector-set! v 0 v) v)",
            "deep" => "(let loop ((n 42) (v #t)) (if (= n 0) v (loop (- n 1) (vector v))))",
            "shared" => "(let ((v (list #t))) (vector v v))",
            "escaped" => r#"(vector #\x1f600 "\x1b;" (string->symbol "a b"))"#,
            "integer" => "(- (expt 10 120))",
            "fraction" => "-123456789012345678901234567891/100000000000000000000000000003",
            "complex" => "1/2-3/7i",
            "zero" => "-0.0",
            "infinity" => "+inf.0",
            "nan" => "+nan.0",
            "tenth" => "0.1",
            "many-digits" => "1.2345678901234567",
            "smallest-subnormal" => "5.0e-324",
            "largest-finite" => "1.7976931348623157e308",
            "finite-complex" => "0.1-1.2345678901234567i",
            _ => unreachable!(),
        };
        vm.eval(source).unwrap().objects.remove(0)
    };
    let persistent = PERSISTENT.load(Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let expected = vm.write_value(&root);
    ACTIVE.store(false, Ordering::Relaxed);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total > 0);
    match kind {
        "cycle" => assert_eq!(expected.as_ref().unwrap_err().kind, ErrorKind::Assertion),
        "shared" => assert_eq!(expected.as_ref().unwrap(), "#((#t) (#t))"),
        "host" => assert_eq!(expected.as_ref().unwrap(), "#<host:writer.probe>"),
        "deep" => assert_eq!(expected.as_ref().unwrap().matches("#(").count(), 42),
        "integer" => assert_eq!(
            expected.as_ref().unwrap(),
            &format!("-1{}", "0".repeat(120))
        ),
        "fraction" => assert_eq!(
            expected.as_ref().unwrap(),
            "-123456789012345678901234567891/100000000000000000000000000003"
        ),
        "complex" => assert_eq!(expected.as_ref().unwrap(), "1/2-3/7i"),
        "zero" => assert_eq!(expected.as_ref().unwrap(), "-0.0"),
        "infinity" => assert_eq!(expected.as_ref().unwrap(), "+inf.0"),
        "nan" => assert_eq!(expected.as_ref().unwrap(), "+nan.0"),
        "tenth" => assert_eq!(expected.as_ref().unwrap(), "0.1"),
        "many-digits" => assert_eq!(expected.as_ref().unwrap(), "1.2345678901234567"),
        "smallest-subnormal" => assert_eq!(expected.as_ref().unwrap(), "5.0E-324|1"),
        "largest-finite" => assert_eq!(expected.as_ref().unwrap(), "1.7976931348623157E308"),
        "finite-complex" => assert_eq!(expected.as_ref().unwrap(), "0.1-1.2345678901234567i"),
        "wide" => assert_eq!(expected.as_ref().unwrap().matches("#t").count(), 8193),
        "escaped" => assert_eq!(expected.as_ref().unwrap(), r#"#(#\x1f600 "\x1b;" a\x20;b)"#),
        _ => unreachable!(),
    }
    for index in 1..=total {
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let attempt = vm.write_value(&root);
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0, "{index}");
        let error = attempt.unwrap_err();
        if kind == "cycle" && index == total {
            assert_eq!(error.kind, ErrorKind::Assertion);
            assert!(error.message.is_empty());
        } else {
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.message.is_empty(), persistent);
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.write_value(&root), expected);
        assert_eq!(vm.call_value(&old, &[]).unwrap().values, ["42"]);
    }
    println!("writer-allocations {mode} {total}");
}

#[test]
fn host_argument_and_result_buffers_recover_without_losing_handles() {
    const CHILD: &str = "PARROT_SCHEME_HOST_LIST_CHILD";
    const NAME: &str = "host_argument_and_result_buffers_recover_without_losing_handles";
    const WIDTH: usize = 193;
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["call", "arguments", "results"]);
        return;
    };
    let kind = allocation_mode(&mode);
    let mut vm = Vm::default();
    let saved = vm.eval("(lambda (x) x)").unwrap().objects.remove(0);
    let yes = vm.import_value(&Datum::Boolean(true), false).unwrap();
    let arm_result = kind == "results";
    let function = NativeFunction::new(1, WIDTH, move |_, args| {
        let output = vec![args[0].clone(); WIDTH];
        if arm_result {
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(output)
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "host lists",
            vec![1],
            BTreeMap::from([("repeat".into(), function)]),
        )
        .unwrap(),
    )
    .unwrap();
    let repeat = vm
        .eval("(import (rnrs) (host lists)) repeat")
        .unwrap()
        .objects
        .remove(0);
    let wide = vec![yes.clone(); WIDTH];
    let outcome = match kind {
        "call" => {
            ACTIVE.store(true, Ordering::Relaxed);
            vm.call_value(&saved, &wide)
        }
        "arguments" => {
            EXACT_BYTES.store(WIDTH * size_of::<Root>(), Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            vm.call_value(&repeat, &wide)
        }
        "results" => vm.call_value(&repeat, std::slice::from_ref(&yes)),
        _ => unreachable!(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    let err = outcome.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Resource);
    let message = if kind == "arguments" {
        "Host handle list allocation failed"
    } else {
        "Host value list allocation failed"
    };
    check_diagnostic(&err, Some(message));
    assert!(!vm.is_running());
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.call_value(&saved, std::slice::from_ref(&yes))
            .unwrap()
            .values,
        ["#t"]
    );
    assert_eq!(
        vm.export_value(&wide[WIDTH - 1]).unwrap(),
        Datum::Boolean(true)
    );
}

#[test]
fn multiple_result_storage_exhaustion_releases_partial_results() {
    use parrot_scheme_rust::{Error, HostIo, HostIoResult, HostStream};
    use std::sync::Arc;

    const CHILD: &str = "PARROT_SCHEME_RESULT_STORAGE_CHILD";
    const NAME: &str = "multiple_result_storage_exhaustion_releases_partial_results";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["texts", "roots", "errors"]);
        return;
    };
    static FLUSHED: AtomicBool = AtomicBool::new(false);
    struct FinalFlush;
    impl HostIo for FinalFlush {
        fn read(&self, _: &mut [u8]) -> HostIoResult<usize> {
            Ok(0)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, stream: HostStream) -> HostIoResult<()> {
            if stream == HostStream::Error {
                FLUSHED.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
    }
    let kind = allocation_mode(&mode);
    let (bytes, message) = match kind {
        "texts" => (
            256 * size_of::<String>(),
            "Result text list allocation failed",
        ),
        "roots" => (
            256 * size_of::<Root>(),
            "Result handle list allocation failed",
        ),
        "errors" => (
            4 * size_of::<(usize, Error)>(),
            "Result print error storage allocation failed",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    vm.eval("(import (rnrs) (rnrs mutable-pairs)) (define ring (cons 0 '())) (set-cdr! ring ring) (define items (vector->list (make-vector 256 #t)))").unwrap();
    let cyclic = "(values 1 ring (if #f #t) 2 ring 3)";
    // Reuse registered root slots so the injection selects the result handle buffer.
    drop(vm.eval("(apply values items)").unwrap());
    vm.set_host_io(Some(Arc::new(FinalFlush))).unwrap();
    vm.start(if kind == "errors" {
        cyclic
    } else {
        "(apply values items)"
    })
    .unwrap();
    for _ in 0..10_000 {
        assert!(matches!(
            vm.run_slice(1).unwrap(),
            parrot_scheme_rust::RunState::Yielded
        ));
        if FLUSHED.load(Ordering::Relaxed) {
            break;
        }
    }
    assert!(FLUSHED.load(Ordering::Relaxed));
    // Final GC now yields after the flush. Complete that maintenance before
    // refusing result buffers, so same-sized GC queues do not steal the probe.
    vm.try_collect_garbage().unwrap();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(std::mem::align_of::<usize>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let outcome = vm.run_slice(1);
    ACTIVE.store(false, Ordering::Relaxed);
    vm.set_host_io(None).unwrap();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    let failure = outcome.unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Resource);
    check_diagnostic(&failure, Some(message));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
    let recovered = vm.eval(cyclic).unwrap();
    assert_eq!(recovered.objects.len(), 6);
    assert_eq!(
        recovered
            .printed_values()
            .map(|v| v.ok())
            .collect::<Vec<_>>(),
        [Some("1"), None, Some("2"), None, Some("3")]
    );
    let wide = vm.eval("(apply values items)").unwrap();
    assert_eq!(wide.objects.len(), 256);
    assert_eq!(wide.values, vec!["#t"; 256]);
}

#[test]
fn failed_capture_growth_keeps_the_committed_prefix_and_recovers() {
    const CHILD: &str = "PARROT_SCHEME_CAPTURE_GROWTH_CHILD";
    const NAME: &str = "failed_capture_growth_keeps_the_committed_prefix_and_recovers";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["out", "err"]);
        return;
    };
    let port = match allocation_mode(&mode) {
        "out" => "current-output-port",
        "err" => "current-error-port",
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.register("arm-growth", |_| {
        EXACT_BYTES.store(8192, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let program = format!(
        "(define p ({port})) (put-string p (make-string 4096 #\\a)) (arm-growth) (put-char p #\\b)"
    );
    let result = vm.eval(&program);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 8192);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Capture output allocation failed"));
    if port == "current-output-port" {
        assert_eq!(vm.captured_output(), "a".repeat(4096));
    }
    let ok = vm
        .eval("(put-char (current-output-port) #\\c) (put-char (current-error-port) #\\d) 42")
        .unwrap();
    assert_eq!(ok.output, "c");
    assert_eq!(ok.error_output, "d");
    assert_eq!(ok.values, ["42"]);
}

#[test]
fn evaluation_capture_copy_failure_preserves_output_and_vm_state() {
    const CHILD: &str = "PARROT_SCHEME_CAPTURE_COPY_CHILD";
    const NAME: &str = "evaluation_capture_copy_failure_preserves_output_and_vm_state";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["out", "err"]);
        return;
    };
    let size = match allocation_mode(&mode) {
        "out" => 4099,
        "err" => 4103,
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.register("arm-capture", move |_| {
        EXACT_BYTES.store(size, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let write = "(define (emit) (put-string (current-output-port) (make-string 4099 #\\a)) (put-string (current-error-port) (make-string 4103 #\\b)))";
    vm.eval(write).unwrap();
    let saved = vm.eval("(lambda () 42)").unwrap().objects.remove(0);
    let program = "(emit) (arm-capture) 17";
    let result = vm.eval(program);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Result output allocation failed"));
    assert_eq!(vm.captured_output(), "a".repeat(4099));
    assert_eq!(vm.call_value(&saved, &[]).unwrap().values, ["42"]);
    let ok = vm.eval("(emit) 23").unwrap();
    assert_eq!(ok.output, "a".repeat(4099));
    assert_eq!(ok.error_output, "b".repeat(4103));
    assert_eq!(ok.values, ["23"]);
    assert_eq!(vm.captured_output(), ok.output);
}

#[test]
fn snapshot_marks_a_failed_binding_preview_and_keeps_earlier_entries() {
    const CHILD: &str = "PARROT_SCHEME_BINDING_PREVIEW_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "snapshot_marks_a_failed_binding_preview_and_keeps_earlier_entries",
            CHILD,
            &["snapshot"],
        );
        return;
    };
    allocation_mode(&mode);
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(import (rnrs)) (define a-preserved #t) (define b-octets (make-bytevector 64 255))")
        .unwrap();
    let expected = vm.debug_snapshot(None).globals["b-octets"].clone();
    EXACT_BYTES.store(128, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let snapshot = vm.debug_snapshot(None);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 128);
    assert!(snapshot.truncated);
    assert_eq!(snapshot.globals["a-preserved"], "#t");
    assert!(!snapshot.globals.contains_key("b-octets"));
    assert_eq!(vm.debug_snapshot(None).globals["b-octets"], expected);
    assert_eq!(
        vm.eval("(+ (bytevector-u8-ref b-octets 0) -213)")
            .unwrap()
            .values,
        ["42"]
    );
}

#[test]
fn debug_previews_report_allocation_failure_and_keep_the_root() {
    const CHILD: &str = "PARROT_SCHEME_PREVIEW_ALLOC_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "debug_previews_report_allocation_failure_and_keep_the_root",
            CHILD,
            &["boolean", "graph", "bytes", "string", "symbol", "char"],
        );
        return;
    };
    let (datum, threshold, alignment) = match allocation_mode(&mode) {
        "boolean" => (Datum::Boolean(false), 1, 1),
        "graph" => (
            Datum::Vector(vec![Datum::Boolean(true); 30]),
            1,
            align_of::<usize>(),
        ),
        "bytes" => (Datum::Bytevector(vec![255; 64]), 64, 1),
        "string" => (Datum::String("😃\n".repeat(67)), 64, 1),
        "symbol" => (Datum::Symbol("?: ".repeat(32)), 64, 1),
        "char" => (Datum::Character('😃'), 1, 1),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    let root = vm.import_value(&datum, true).unwrap();
    let expected = vm.debug_preview(&root).unwrap();
    THRESHOLD.store(threshold, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let outcome = vm.debug_preview(&root);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = outcome.unwrap_err();
    assert!(FAILED_BYTES.load(Ordering::Relaxed) >= threshold);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Debug preview allocation failed"));
    vm.collect_garbage();
    assert_eq!(vm.debug_preview(&root).unwrap(), expected);
    assert_eq!(vm.export_value(&root).unwrap(), datum);
    assert_eq!(vm.eval("(+ 19 23)").unwrap().values, ["42"]);
}

#[test]
fn snapshot_storage_failure_preserves_program_and_partial_diagnostics() {
    use parrot_scheme_rust::{DebugFrame, Error};

    const CHILD: &str = "PARROT_SCHEME_SNAPSHOT_STORAGE_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "snapshot_storage_failure_preserves_program_and_partial_diagnostics",
            CHILD,
            &["global", "local", "frames", "live-global"],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    let global = "z".repeat(877);
    let local = "x".repeat(757);
    let (bytes, alignment) = match mode {
        "global" | "live-global" => (global.len(), 1),
        "local" => (local.len(), 1),
        "frames" => (4 * size_of::<DebugFrame>(), align_of::<DebugFrame>()),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    let fail = NativeFunction::new(0, 0, move |_, _| {
        let error = Error::new(ErrorKind::Resource, "original error");
        ACTIVE.store(true, Ordering::Relaxed);
        Err(error)
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "snapshot probe",
            vec![1],
            BTreeMap::from([("host-failure".into(), fail)]),
        )
        .unwrap(),
    )
    .unwrap();
    vm.eval(&format!(
        "(import (rnrs) (snapshot probe)) (define a-preserved 17) (define {global} 23)"
    ))
    .unwrap();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
    if mode == "live-global" {
        assert_eq!(vm.debug_snapshot(None).globals[&global], "23");
        ACTIVE.store(true, Ordering::Relaxed);
        let snapshot = vm.debug_snapshot(None);
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(snapshot.truncated);
        assert_eq!(snapshot.globals["a-preserved"], "17");
        assert!(!snapshot.globals.contains_key(&global));
        assert_eq!(vm.debug_snapshot(None).globals[&global], "23");
    } else {
        let program = format!("(define (f {local}) (+ {local} (host-failure))) (f 7)");
        let outcome = vm.eval_named("snapshot.ss", &program);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(error.message, "original error");
        assert_eq!(
            error.span.as_deref().unwrap().text().unwrap(),
            Some("(host-failure)")
        );
        assert!(error.call_trace().frames()[0].procedure.starts_with('f'));
    }
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(
        vm.eval(&format!("(+ a-preserved {global} 2)"))
            .unwrap()
            .values,
        ["42"]
    );
}

#[test]
fn failing_trace_storage_preserves_the_primary_error_and_captured_frames() {
    use parrot_scheme_rust::{CallFrame, CallTrace, DebugSnapshot, Error};

    const CHILD: &str = "PARROT_SCHEME_TRACE_STORAGE_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "failing_trace_storage_preserves_the_primary_error_and_captured_frames",
            CHILD,
            &[
                "name",
                "first-frames",
                "more-frames",
                "trace-box",
                "snapshot-box",
            ],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    let outer = "long-caller-name".repeat(17);
    let source = format!(
        "(define (leaf) (host-failure))
         (define ({outer} n) (if (= n 0) (+ 1 (leaf)) (+ 1 ({outer} (- n 1)))))
         ({outer} 8)"
    );
    let make_vm = |inject| {
        let mut vm = Vm::default();
        vm.register("host-failure", move |_| {
            let error = Error::new(ErrorKind::Resource, "original host failure");
            ACTIVE.store(inject, Ordering::Relaxed);
            Err(error)
        })
        .unwrap();
        vm
    };
    let expected = make_vm(false).eval_named("trace.ss", &source).unwrap_err();
    let frames = expected.call_trace().frames();
    assert!(frames.len() > 4 && frames[1].procedure.starts_with(&outer));
    let (bytes, align, retained) = match mode {
        "name" => (frames[1].procedure.len(), 1, 1),
        "first-frames" => (4 * size_of::<CallFrame>(), align_of::<CallFrame>(), 0),
        "more-frames" => (8 * size_of::<CallFrame>(), align_of::<CallFrame>(), 4),
        "trace-box" => (size_of::<CallTrace>(), align_of::<CallTrace>(), 0),
        "snapshot-box" => (
            size_of::<DebugSnapshot>(),
            align_of::<DebugSnapshot>(),
            frames.len(),
        ),
        _ => unreachable!(),
    };
    let mut vm = make_vm(true);
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align, Ordering::Relaxed);
    let outcome = vm.eval_named("trace.ss", &source);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    let error = outcome.unwrap_err();
    assert_eq!(error.kind, expected.kind);
    assert_eq!(error.message, expected.message);
    assert_eq!(error.offset, expected.offset);
    let span = error.span.as_deref().unwrap();
    assert_eq!(span.name, "trace.ss");
    assert_eq!(span.text().unwrap(), Some("(host-failure)"));
    let trace = error.call_trace();
    assert_eq!(trace.frames().len(), retained);
    assert_eq!(
        trace.truncated(),
        matches!(mode, "name" | "first-frames" | "more-frames")
    );
    for (actual, expected) in trace.frames().iter().zip(frames) {
        assert_eq!(actual.procedure, expected.procedure);
        assert_eq!(actual.span.start_byte, expected.span.start_byte);
    }
    assert!(!vm.is_running());
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn cleanup_diagnostics_preserve_the_operation_on_allocation_failure() {
    use parrot_scheme_rust::{Error, HostIo, HostIoResult, HostStream};
    use std::sync::Arc;

    const CHILD: &str = "PARROT_SCHEME_CLEANUP_DIAGNOSTIC_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "cleanup_diagnostics_preserve_the_operation_on_allocation_failure",
            CHILD,
            &["empty", "full", "spare", "fatal"],
        );
        return;
    };
    struct FlushProbe(AtomicUsize);
    impl HostIo for FlushProbe {
        fn read(&self, _: &mut [u8]) -> HostIoResult<usize> {
            Ok(0)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, stream: HostStream) -> HostIoResult<()> {
            self.0.fetch_add(1, Ordering::Relaxed);
            if stream == HostStream::Output {
                return Err("output flush failed".into());
            }
            EXACT_BYTES.store(4 * std::mem::size_of::<Error>(), Ordering::Relaxed);
            PAYLOAD_ALIGNMENT.store(std::mem::align_of::<Error>(), Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            Ok(())
        }
    }
    let kind = allocation_mode(&mode);
    let primary = if kind == "fatal" {
        ErrorKind::Fatal
    } else {
        ErrorKind::Resource
    };
    let previous = usize::from(kind == "full") * 2;
    let spare = kind == "spare";
    let mut vm = Vm::default();
    vm.register("fail-operation", move |_| {
        let mut error = Error::new(primary, "operation failed");
        error.suppressed = Vec::with_capacity(previous + usize::from(spare));
        for _ in 0..previous {
            error
                .suppressed
                .push(Error::new(ErrorKind::Host, "previous"));
        }
        Err(error)
    })
    .unwrap();
    let host = Arc::new(FlushProbe(AtomicUsize::new(0)));
    vm.set_host_io(Some(host.clone())).unwrap();
    let result = vm.eval_named("cleanup.ss", "(fail-operation)");
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, primary);
    assert_eq!(error.message, "operation failed");
    assert_eq!(error.span.as_deref().unwrap().name, "cleanup.ss");
    assert_eq!(host.0.load(Ordering::Relaxed), 2);
    assert_eq!(error.suppressed.len(), previous + usize::from(spare));
    assert!(
        error.suppressed[..previous]
            .iter()
            .all(|e| e.message == "previous")
    );
    if spare {
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
        assert_eq!(error.suppressed[0].kind, ErrorKind::Io);
    } else {
        assert_eq!(
            FAILED_BYTES.load(Ordering::Relaxed),
            4 * std::mem::size_of::<Error>()
        );
    }
    vm.set_host_io(None).unwrap();
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn error_location_survives_a_rejected_span_allocation() {
    use parrot_scheme_rust::{DatumReader, Error, Limits, SourceSpan};

    const CHILD: &str = "PARROT_SCHEME_SPAN_DIAGNOSTIC_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "error_location_survives_a_rejected_span_allocation",
            CHILD,
            &["attach", "replace", "reader", "runtime"],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    let arm = || {
        EXACT_BYTES.store(std::mem::size_of::<SourceSpan>(), Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(std::mem::align_of::<SourceSpan>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
    };
    match kind {
        "attach" | "replace" => {
            let initial = SourceSpan::synthetic("a.ss", 1, 3, 1, 2);
            let next = SourceSpan::synthetic("b.ss", 8, 9, 2, 3);
            let mut error = Error::new(ErrorKind::Syntax, "invalid form");
            error.incomplete = true;
            if kind == "replace" {
                error = error.with_span(initial);
            }
            arm();
            let result = error.with_span(next);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.kind, ErrorKind::Syntax);
            assert_eq!(result.message, "invalid form");
            assert!(result.incomplete);
            assert_eq!(result.offset, Some(8));
            if kind == "replace" {
                assert_eq!(result.span.unwrap().line, 2);
                assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
                return;
            }
            assert!(result.span.is_none());
        }
        "reader" => {
            let mut reader = DatumReader::new("bad.ss", " \n  )", Limits::default()).unwrap();
            arm();
            let rejected = reader.read_next();
            ACTIVE.store(false, Ordering::Relaxed);
            let error = rejected.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Reader);
            assert_eq!(error.message, "Unexpected closing bracket");
            assert_eq!(error.offset, Some(4));
            assert!(error.span.is_none());
            let retry = reader.read_next().unwrap_err();
            assert_eq!(retry.span.unwrap().start_byte, 4);
        }
        "runtime" => {
            static ARM_CALLBACK: AtomicBool = AtomicBool::new(false);
            let mut vm = Vm::default();
            vm.register("host-failure", move |_| {
                let error = Error::new(ErrorKind::Resource, "host quota");
                if ARM_CALLBACK.load(Ordering::Relaxed) {
                    arm();
                }
                Err(error)
            })
            .unwrap();
            let source = "   (host-failure)";
            let expected = vm.eval_named("host.ss", source).unwrap_err();
            let offset = expected.span.unwrap().start_byte;
            assert_eq!(expected.kind, ErrorKind::Resource);
            ARM_CALLBACK.store(true, Ordering::Relaxed);
            let rejected = vm.eval_named("host.ss", source);
            ACTIVE.store(false, Ordering::Relaxed);
            let error = rejected.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(error.message, "host quota");
            assert_eq!(error.offset, Some(offset));
            assert!(error.span.is_none());
            assert!(!vm.is_running());
            assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        }
        _ => unreachable!(),
    }
    assert_eq!(
        FAILED_BYTES.load(Ordering::Relaxed),
        std::mem::size_of::<SourceSpan>()
    );
}

#[test]
fn located_copies_and_dotted_tails_report_allocation_failure() {
    use parrot_scheme_rust::{DatumReader, Limits};
    const CHILD: &str = "PARROT_SCHEME_LOCATED_COPY_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "located_copies_and_dotted_tails_report_allocation_failure",
            CHILD,
            &["dot", "string", "symbol", "octets"],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    const WIDTH: usize = 4097;
    let (source, bytes, message) = match kind {
        "dot" => (
            "(#t . #f)".to_owned(),
            std::mem::size_of::<Datum>(),
            "Reader dotted tail allocation failed",
        ),
        "string" => (
            format!("'\"{}\"", "x".repeat(WIDTH)),
            WIDTH,
            "Reader location value allocation failed",
        ),
        "symbol" => (
            format!("'{}", "x".repeat(WIDTH)),
            WIDTH,
            "Reader location value allocation failed",
        ),
        "octets" => (
            format!("'#vu8({})", "0 ".repeat(WIDTH)),
            WIDTH,
            "Reader location value allocation failed",
        ),
        _ => unreachable!(),
    };
    let offset = source.len() - usize::from(kind == "dot");
    let mut reader = DatumReader::new("located.ss", &(source + " 42"), Limits::default()).unwrap();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let rejected = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = rejected.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.offset, Some(offset));
    check_diagnostic(&error, Some(message));
    if kind != "dot" {
        assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
        assert!(reader.read_next().unwrap().is_none());
    }
    let mut clean = DatumReader::new("retry.ss", "(#t . #f)", Limits::default()).unwrap();
    assert_eq!(
        clean.read_next().unwrap().unwrap().value.write(),
        "(#t . #f)"
    );
}

#[test]
fn reader_frame_growth_preserves_opener_and_node_quota() {
    use parrot_scheme_rust::{DatumReader, Limits};
    const CHILD: &str = "PARROT_SCHEME_READER_FRAME_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "reader_frame_growth_preserves_opener_and_node_quota",
            CHILD,
            &["list", "vector", "bytes", "quote", "syntax", "growing"],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    let (source, expected) = match kind {
        "list" => ("[42]".to_owned(), "(42)"),
        "vector" => ("#(42)".to_owned(), "#(42)"),
        "bytes" => ("#vu8(42)".to_owned(), "#vu8(42)"),
        "quote" => ("'42".to_owned(), "(quote 42)"),
        "syntax" => ("#'42".to_owned(), "(syntax 42)"),
        "growing" => ("'".repeat(48) + "42", ""),
        _ => unreachable!(),
    };
    let limits = Limits {
        syntax_nodes: if kind == "growing" { 50 } else { 3 },
        ..Limits::default()
    };
    let mut reader = DatumReader::new("frame.ss", &(source + " 71"), limits).unwrap();
    THRESHOLD.store(if kind == "growing" { 2048 } else { 64 }, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let rejected = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = rejected.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Reader frame stack allocation failed"));
    let offset = error.offset.unwrap();
    let remaining = reader.read_next().unwrap().unwrap();
    assert_eq!(remaining.span.start_byte, offset);
    if kind == "growing" {
        assert!((1..48).contains(&offset));
        let quotes = 48 - offset;
        assert_eq!(
            remaining.value.write(),
            "(quote ".repeat(quotes) + "42" + &")".repeat(quotes)
        );
    } else {
        assert_eq!(offset, 0);
        assert_eq!(remaining.value.write(), expected);
    }
    assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "71");
    assert!(reader.read_next().unwrap().is_none());
}

#[test]
fn stream_growth_failure_preserves_unconsumed_input() {
    use parrot_scheme_rust::{Cancellation, DatumInput, Limits, StreamDatumReader};
    use std::cell::Cell;
    const CHILD: &str = "PARROT_SCHEME_STREAM_GROWTH_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "stream_growth_failure_preserves_unconsumed_input",
            CHILD,
            &[
                "initial",
                "string",
                "symbol",
                "name",
                "borrowed-text",
                "borrowed-handle",
            ],
        );
        return;
    };
    struct Input<'a> {
        text: &'a str,
        at: &'a Cell<usize>,
    }
    impl DatumInput for Input<'_> {
        fn peek(&mut self, ahead: usize) -> parrot_scheme_rust::Result<Option<char>> {
            Ok(self.text[self.at.get()..].chars().nth(ahead))
        }
        fn take(&mut self) -> parrot_scheme_rust::Result<Option<char>> {
            let ch = self.peek(0)?;
            if let Some(c) = ch {
                self.at.set(self.at.get() + c.len_utf8());
            }
            Ok(ch)
        }
    }
    let kind = allocation_mode(&mode);
    let (text, position, growth) = match kind {
        "name" | "borrowed-text" | "borrowed-handle" => ("42".to_owned(), 0, 0),
        "initial" => ("42 71".to_owned(), 0, 8),
        "string" => (format!("\"{}42 \" 71", "x".repeat(4095)), 4096, 8192),
        "symbol" => (format!("{}42 71", "x".repeat(4096)), 4096, 8192),
        _ => unreachable!(),
    };
    let at = Cell::new(0);
    let input = Input {
        text: &text,
        at: &at,
    };
    if matches!(kind, "name" | "borrowed-text" | "borrowed-handle") {
        let name = String::from("流式输入.ss");
        let token = Cancellation::default();
        let limits = Limits::default();
        limit_injection_to_current_thread();
        if kind == "borrowed-handle" {
            COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(2, Ordering::Relaxed);
        }
        ACTIVE.store(true, Ordering::Relaxed);
        let failed = if kind == "name" {
            StreamDatumReader::new(name, input, limits, token.clone())
        } else {
            StreamDatumReader::from_borrowed_name(&name, input, limits, token.clone())
        };
        ACTIVE.store(false, Ordering::Relaxed);
        let error = failed.err().expect("stream name allocation must fail");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0);
        check_diagnostic(&error, Some("Cannot retain source name"));
        assert_eq!(at.get(), 0);
        let mut retry = StreamDatumReader::from_borrowed_name(
            "流式输入.ss",
            Input {
                text: &text,
                at: &at,
            },
            Limits::default(),
            token,
        )
        .unwrap();
        let datum = retry.read_next().unwrap().unwrap();
        assert_eq!(datum.value.write(), "42");
        assert_eq!(datum.span.name.as_str(), "流式输入.ss");
        assert_eq!((datum.span.start_byte, datum.span.end_byte), (0, 2));
        assert!(retry.read_next().unwrap().is_none());
        return;
    }
    let mut reader = StreamDatumReader::new(
        "stream.ss",
        input,
        Limits::default(),
        Cancellation::default(),
    )
    .unwrap();
    THRESHOLD.store(growth, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), growth);
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(error.offset, Some(position));
    check_diagnostic(&error, Some("Reader stream buffer allocation failed"));
    assert_eq!(at.get(), position);
    let next = reader.read_next().unwrap().unwrap();
    assert_eq!(next.value.write(), "42");
    assert_eq!(next.span.start_byte, position);
    assert_eq!(at.get(), position + 2);
}

#[test]
fn lexical_diagnostics_preserve_kind_and_offset_when_message_allocation_fails() {
    use std::num::NonZeroUsize;
    const NAME: &str = "lexical_diagnostics_preserve_kind_and_offset_when_message_allocation_fails";
    const CHILD: &str = "PARROT_SCHEME_LEXICAL_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "escape",
                "incomplete",
                "digit",
                "character",
                "string",
                "limit",
            ],
        );
        return;
    };
    let (source, message, end, incomplete) = match allocation_mode(&mode) {
        "escape" => (
            "abc\\q".to_string(),
            "Expected inline identifier hex escape",
            4,
            false,
        ),
        "incomplete" => ("ab\\x".to_string(), "Unclosed inline hex escape", 4, true),
        "digit" => ("a\\xg".to_string(), "Invalid Unicode escape", 4, false),
        "character" => ("#\\xD800".to_string(), "Invalid character scalar", 7, false),
        "string" => ("\"\\q".to_string(), "Unknown string escape", 3, false),
        "limit" => (
            "a".repeat(65537),
            "Token exceeds length limit",
            65537,
            false,
        ),
        _ => unreachable!(),
    };
    let expected_kind = if end == 65537 {
        ErrorKind::Restriction
    } else {
        ErrorKind::Reader
    };
    let mut vm = Vm::default();
    vm.eval("(define retained 41)").unwrap();
    let mut submission = vm.prepare_named("lexical.ss", &source).unwrap();
    EXACT_BYTES.store(message.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = submission.read_slice(NonZeroUsize::MAX).unwrap_err();
    while submission.discard_slice(NonZeroUsize::MIN).is_pending() {}
    drop(submission);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), message.len());
    assert!(error.message.is_empty());
    assert_eq!(error.kind, expected_kind);
    assert_eq!(error.offset, Some(end));
    assert_eq!(error.incomplete, incomplete);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}

#[test]
fn text_reader_reports_failed_literal_and_identifier_growth() {
    use parrot_scheme_rust::{DatumReader, Limits, read};
    const CHILD: &str = "PARROT_SCHEME_READER_TEXT_CHILD";
    let Ok(kind) = std::env::var(CHILD) else {
        run_allocation_children(
            "text_reader_reports_failed_literal_and_identifier_growth",
            CHILD,
            &[
                "plain-string",
                "located-string",
                "plain-name",
                "located-name",
                "plain-escape",
                "located-escape",
                "plain-padded",
                "located-padded",
            ],
        );
        return;
    };
    let kind = allocation_mode(&kind);
    let (source, expected) = if kind.ends_with("-string") {
        let text = "\u{1f642}".repeat(2048);
        (format!("\"{text}\\n\" 42"), Datum::String(text + "\n"))
    } else if kind.ends_with("-escape") {
        // 最后一个转义写入解码缓冲区时，4096 个已有字节需要扩容。
        let prefix = "x".repeat(4096);
        (format!("{prefix}\\x61; 42"), Datum::Symbol(prefix + "a"))
    } else if kind.ends_with("-padded") {
        (
            format!("x\\x{}61; 42", "0".repeat(8192)),
            Datum::Symbol("xa".into()),
        )
    } else {
        let text = "language".repeat(1024);
        (format!("{text} 42"), Datum::Symbol(text))
    };
    let mut reader = DatumReader::new("text.ss", &source, Limits::default()).unwrap();
    let located = kind.starts_with("located-");
    THRESHOLD.store(8192, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    if kind.ends_with("-padded") {
        let first = if located {
            reader.read_next().unwrap().unwrap().value
        } else {
            read(&source, &Limits::default()).unwrap().remove(0)
        };
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
        assert_eq!(first, expected);
        if located {
            assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
        }
        return;
    }
    let error = if located {
        reader.read_next().err()
    } else {
        read(&source, &Limits::default()).err()
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = error.expect("expected text storage rejection");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) >= 8192);
    check_diagnostic(&error, Some("Reader text allocation failed"));
    if kind == "located-escape" {
        assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
    }
    let forms = read(&source, &Limits::default()).unwrap();
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0], expected);
    assert_eq!(forms[1].write(), "42");
}

#[test]
fn reader_wide_inputs_recover_from_allocation_failures() {
    use parrot_scheme_rust::{DatumReader, Limits, LocatedDatum, read};
    const CHILD: &str = "PARROT_SCHEME_READER_ALLOC_CHILD";
    let Ok(kind) = std::env::var(CHILD) else {
        run_allocation_children(
            "reader_wide_inputs_recover_from_allocation_failures",
            CHILD,
            &["plain-octets", "located-octets", "top-forms", "plain-forms"],
        );
        return;
    };
    let kind = allocation_mode(&kind);
    let octets = kind.ends_with("octets");
    let located = matches!(kind, "located-octets" | "top-forms");
    let text = if octets {
        format!("#vu8({}) 43", "42 ".repeat(8193))
    } else {
        "#t ".repeat(1024)
    };
    let mut reader = DatumReader::new("allocation.ss", &text, Limits::default()).unwrap();
    let (threshold, alignment) = if octets {
        (8192, 1)
    } else if located {
        (128 * size_of::<LocatedDatum>(), align_of::<LocatedDatum>())
    } else {
        (128 * size_of::<Datum>(), align_of::<Datum>())
    };
    THRESHOLD.store(threshold, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = if located {
        reader.read_all().err()
    } else {
        read(&text, &Limits::default()).err()
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = error.expect("reader should report a rejected allocation");
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(
        &error,
        Some(if octets {
            "Reader bytevector allocation failed"
        } else {
            "Reader forms allocation failed"
        }),
    );
    let retry = read(&text, &Limits::default()).unwrap();
    if octets {
        assert_eq!(retry[0], Datum::Bytevector(vec![42; 8193]));
        assert_eq!(retry[1].write(), "43");
    } else {
        assert_eq!(retry.len(), 1024);
    }
}

#[test]
fn unlocated_bytevector_reader_avoids_staging_a_wide_datum_array() {
    use parrot_scheme_rust::{Limits, read};
    const CHILD: &str = "PARROT_SCHEME_READER_STAGING_CHILD";
    if std::env::var_os(CHILD).is_none() {
        run_container_children(
            "unlocated_bytevector_reader_avoids_staging_a_wide_datum_array",
            CHILD,
            &["probe"],
        );
        return;
    }
    let text = format!("#vu8({})", "249 ".repeat(8193));
    THRESHOLD.store(4096 * size_of::<Datum>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<Datum>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = read(&text, &Limits::default());
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert_eq!(result.unwrap(), [Datum::Bytevector(vec![249; 8193])]);
}

#[test]
fn located_top_level_bytevector_moves_without_copying_the_payload() {
    use parrot_scheme_rust::{DatumReader, Limits};
    const CHILD: &str = "PARROT_SCHEME_READER_COPY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        run_container_children(
            "located_top_level_bytevector_moves_without_copying_the_payload",
            CHILD,
            &["probe"],
        );
        return;
    }
    const WIDTH: usize = 8193;
    let text = format!("#vu8({}) 42", "7 ".repeat(WIDTH));
    let mut reader = DatumReader::new("wide.ss", &text, Limits::default()).unwrap();
    PAYLOAD_MULTIPLE.store(WIDTH, Ordering::Relaxed);
    THRESHOLD.store(WIDTH, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    let node = result.unwrap().unwrap();
    assert_eq!(node.value, Datum::Bytevector(vec![7; WIDTH]));
    assert_eq!(node.children.len(), WIDTH);
    assert_eq!(node.children.last().unwrap().span.end_byte, text.len() - 5);
    assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
}

#[test]
fn character_and_octet_output_recovers_from_a_rejected_allocation() {
    const CHILD: &str = "PARROT_SCHEME_CONSTRUCTOR_OOM_CHILD";
    let Ok(kind) = std::env::var(CHILD) else {
        run_allocation_children(
            "character_and_octet_output_recovers_from_a_rejected_allocation",
            CHILD,
            &["string", "list->string", "u8-list->bytevector"],
        );
        return;
    };
    let kind = allocation_mode(&kind);
    let (alignment, width, create, convert, inspect) = match kind {
        "u8-list->bytevector" => (
            1,
            1,
            "(bytevector->u8-list (make-bytevector 4096 255))",
            "(u8-list->bytevector src)",
            "(bytevector-length converted)",
        ),
        "string" | "list->string" => (
            core::mem::align_of::<char>(),
            core::mem::size_of::<char>(),
            r"(string->list (make-string 4096 #\x1F642))",
            if kind == "string" {
                "(apply string src)"
            } else {
                "(list->string src)"
            },
            "(string-length converted)",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    let once = AtomicBool::new(true);
    let kept = std::sync::Arc::new(std::sync::Mutex::new(None));
    let hold = kept.clone();
    let arm = NativeFunction::new(1, 1, move |_, args| {
        *hold.lock().unwrap() = Some(args[0].clone());
        if once.swap(false, Ordering::Relaxed) {
            THRESHOLD.store(4096 * width, Ordering::Relaxed);
            PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(vec![])
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "constructor probe",
            vec![1],
            BTreeMap::from([("arm".into(), arm)]),
        )
        .unwrap(),
    )
    .unwrap();
    let program = format!(
        "(import (rnrs) (constructor probe))
        (let ((src {create})) (arm src)
          (guard (c (else 'swallowed)) (let ((converted {convert})) {inspect})))"
    );
    let outcome = vm.eval(&program);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = outcome.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource, "{error:?}");
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 4096 * width);
    check_diagnostic(&error, None);
    vm.collect_garbage();
    let saved = kept.lock().unwrap().take().unwrap();
    let printed = vm.write_value(&saved).unwrap();
    assert_eq!(printed.split_whitespace().count(), 4096);
    let scalar = if kind == "u8-list->bytevector" {
        "255"
    } else {
        r"#\x1F642"
    };
    let expected = vm.eval(scalar).unwrap();
    assert!(
        printed
            .trim_matches(['(', ')'])
            .split_whitespace()
            .all(|v| v == expected.values[0])
    );
    assert_eq!(vm.eval(&program).unwrap().values, ["4096"]);
}

#[test]
fn sequence_conversion_avoids_staging_and_recovers_from_copy_failure() {
    use std::sync::{Arc, Mutex};

    const CHILD: &str = "PARROT_SCHEME_SEQUENCE_ALLOCATION_CHILD";
    const LEN: usize = 4099;
    let Ok(operation) = std::env::var(CHILD) else {
        run_allocation_children(
            "sequence_conversion_avoids_staging_and_recovers_from_copy_failure",
            CHILD,
            &["vector->list", "bytevector->u8-list", "bytevector-copy"],
        );
        return;
    };
    let operation = allocation_mode(&operation);
    let copying = operation == "bytevector-copy";
    let kept = Arc::new(Mutex::new(None));
    let hold = kept.clone();
    let first = AtomicBool::new(true);
    let arm = NativeFunction::new(1, 1, move |_, args| {
        *hold.lock().unwrap() = Some(args[0].clone());
        if first.swap(false, Ordering::Relaxed) {
            THRESHOLD.store(LEN, Ordering::Relaxed);
            // Reject a whole input payload, independent of the target's Value width.
            PAYLOAD_MULTIPLE.store(if copying { 0 } else { LEN }, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(vec![])
    })
    .unwrap();
    let finish = NativeFunction::new(0, 0, |_, _| {
        ACTIVE.store(false, Ordering::Relaxed);
        Ok(vec![])
    })
    .unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(
        NativeLibrary::new(
            "sequence probe",
            vec![1],
            BTreeMap::from([("arm".into(), arm), ("finish".into(), finish)]),
        )
        .unwrap(),
    )
    .unwrap();
    let kind = if operation == "vector->list" {
        "vector"
    } else {
        "bytevector"
    };
    let inspect = if copying {
        "(bytevector-u8-set! converted 0 99) (list (bytevector-length converted) (bytevector-u8-ref source 0))"
    } else {
        "(list (length converted) (car converted))"
    };
    let source = format!(
        "(import (rnrs) (sequence probe))
        (let ((source (make-{kind} {LEN} 7)))
          (arm source)
          (let ((converted ({operation} source))) (finish) {inspect}))"
    );
    let attempt = vm.eval(&source);
    ACTIVE.store(false, Ordering::Relaxed);
    if copying {
        let error = attempt.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource, "{error:?}");
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), LEN);
        check_diagnostic(&error, Some("Bytevector copy allocation failed"));
        vm.collect_garbage();
        let original = kept.lock().unwrap().take().unwrap();
        assert_eq!(
            vm.export_value(&original).unwrap(),
            Datum::Bytevector(vec![7; LEN])
        );
        assert_eq!(vm.eval(&source).unwrap().values, ["(4099 7)"]);
    } else {
        assert_eq!(attempt.unwrap().values, ["(4099 7)"]);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    }
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn integer_field_lists_handle_payload_allocation_failure() {
    const CHILD: &str = "PARROT_SCHEME_INTEGER_FIELDS_OOM";
    const BYTES: usize = 8206;
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "integer_field_lists_handle_payload_allocation_failure",
            CHILD,
            &[
                "bytevector->uint-list",
                "bytevector->sint-list",
                "uint-list->bytevector",
                "sint-list->bytevector",
            ],
        );
        return;
    };
    let operation = allocation_mode(&mode);
    let decoding = operation.starts_with("bytevector->");
    let signed = operation.contains("sint");
    let once = AtomicBool::new(true);
    let mut vm = Vm::default();
    vm.register("arm-field-allocation", move |_| {
        if once.swap(false, Ordering::Relaxed) {
            EXACT_BYTES.store(BYTES, Ordering::Relaxed);
            PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
        }
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    vm.register("finish-field-allocation", |_| {
        ACTIVE.store(false, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let input = if decoding {
        "(make-bytevector 8206 255)"
    } else if signed {
        "(do ((i 0 (+ i 1)) (l '() (cons -1 l))) ((= i 4103) l))"
    } else {
        "(do ((i 0 (+ i 1)) (l '() (cons 65535 l))) ((= i 4103) l))"
    };
    vm.eval(&format!("(define src {input}) (define result #f)"))
        .unwrap();
    let program = format!(
        "(arm-field-allocation) (guard (c (else 'swallowed)) (set! result ({operation} src 'big 2))) (finish-field-allocation) 'done"
    );
    let attempt = vm.eval(&program);
    ACTIVE.store(false, Ordering::Relaxed);
    if decoding {
        assert_eq!(attempt.unwrap().values, ["done"]);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    } else {
        let error = attempt.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), BYTES);
        check_diagnostic(&error, Some("Bytevector allocation failed"));
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval("(list result (length src))").unwrap().values,
            ["(#f 4103)"]
        );
        assert_eq!(vm.eval(&program).unwrap().values, ["done"]);
    }
    let (check, expected) = if decoding {
        (
            "(list (length result) (car result) (list-ref result 4102) (bytevector-u8-ref src 8205))",
            if signed {
                "(4103 -1 -1 255)"
            } else {
                "(4103 65535 65535 255)"
            },
        )
    } else {
        (
            "(list (bytevector-length result) (bytevector-u8-ref result 0) (bytevector-u8-ref result 8205))",
            "(8206 255 255)",
        )
    };
    assert_eq!(vm.eval(check).unwrap().values, [expected]);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn filling_existing_vectors_needs_no_second_payload_allocation() {
    run_fill_probe(
        "filling_existing_vectors_needs_no_second_payload_allocation",
        &["vector", "bytevector"],
    );
}

#[test]
fn string_fill_checks_type_and_updates_existing_storage() {
    run_fill_probe(
        "string_fill_checks_type_and_updates_existing_storage",
        &["string", "wrong-type"],
    );
}

fn run_fill_probe(test: &str, kinds: &[&str]) {
    const CHILD: &str = "PARROT_SCHEME_FILL_OOM_CHILD";
    let Ok(kind) = std::env::var(CHILD) else {
        run_container_children(test, CHILD, kinds);
        return;
    };
    let mut vm = Vm::default();
    let arm = NativeFunction::new(0, 0, |_, _| {
        THRESHOLD.store(32_771, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(vec![])
    })
    .unwrap();
    let finish = NativeFunction::new(0, 0, |_, _| {
        ACTIVE.store(false, Ordering::Relaxed);
        Ok(vec![])
    })
    .unwrap();
    vm.add_native_library(
        NativeLibrary::new(
            "fill probe",
            vec![1],
            BTreeMap::from([("arm".into(), arm), ("finish".into(), finish)]),
        )
        .unwrap(),
    )
    .unwrap();
    let (body, expected) = match kind.as_str() {
        "string" => (
            r"(let* ((s (make-string 32771 #\a)) (alias s))
            (arm) (string-fill! s #\x1F642) (finish)
            (list (char->integer (string-ref alias 0)) (char->integer (string-ref alias 32770))))"
                .into(),
            "(128578 128578)",
        ),
        "wrong-type" => (
            r"(let ((v (make-vector 32771 0)))
            (arm) (let ((rejected (guard (c (else #t)) (string-fill! v #\a) #f)))
                (finish) (list rejected (vector-ref v 0))))"
                .into(),
            "(#t 0)",
        ),
        "vector" | "bytevector" => {
            let get = if kind == "vector" {
                "vector-ref"
            } else {
                "bytevector-u8-ref"
            };
            (
                format!(
                    "(let* ((v (make-{kind} 32771 0)) (alias v))
                (arm) ({kind}-fill! v 231) (finish)
                (list ({get} alias 0) ({get} alias 32770)))"
                ),
                "(231 231)",
            )
        }
        _ => unreachable!(),
    };
    let src = format!("(import (rnrs) (rnrs mutable-strings) (fill probe)) {body}");
    assert_eq!(vm.eval(&src).unwrap().values, [expected]);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
}

#[cfg(feature = "std")]
#[test]
fn executor_rejects_failed_source_copy_without_consuming_capacity() {
    use parrot_scheme_rust::{EngineConfig, SchemeExecutor};
    use std::time::Duration;

    const CHILD: &str = "PARROT_SCHEME_EXECUTOR_OOM_CHILD";
    if std::env::var_os(CHILD).is_none() {
        run_container_children(
            "executor_rejects_failed_source_copy_without_consuming_capacity",
            CHILD,
            &["source"],
        );
        return;
    }
    let wait = Duration::from_secs(10);
    let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).unwrap();
    let previous = executor.submit("7").unwrap();
    assert_eq!(previous.wait(wait).unwrap().values, ["7"]);
    let source = format!(";{}\n(+ 40 2)", "x".repeat(65_521));
    THRESHOLD.store(source.len(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let attempt = executor.submit(&source);
    ACTIVE.store(false, Ordering::Relaxed);
    let Err(error) = attempt else {
        panic!("submission succeeded after its source allocation failed");
    };
    assert_eq!(error.kind, ErrorKind::Resource, "{error:?}");
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), source.len());
    assert_eq!(
        executor.submit(&source).unwrap().wait(wait).unwrap().values,
        ["42"]
    );
    executor.close();
    assert!(executor.await_termination(wait).unwrap());
    assert!(!previous.is_cancellation_requested());
}

#[test]
fn fixed_container_allocation_failures_leave_the_vm_usable() {
    const CHILD: &str = "PARROT_SCHEME_CONTAINER_OOM_CHILD";
    const LEN: usize = 50_297;
    if let Ok(kind) = std::env::var(CHILD) {
        let kind = allocation_mode(&kind);
        let mut vm = Vm::default();
        let kept = vm.import_value(&Datum::Boolean(true), true).unwrap();
        let source = format!("(make-{kind} {LEN})");
        vm.start(&source).unwrap();
        THRESHOLD.store(LEN, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = vm.run_slice(100_000);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource, "{error:?}");
        check_diagnostic(&error, Some("Container buffer allocation failed"));
        assert!(FAILED_BYTES.load(Ordering::Relaxed) >= LEN);
        vm.collect_garbage();
        assert_eq!(vm.write_value(&kept).unwrap(), "#t");
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        let retry = format!("({kind}-length {source})");
        assert_eq!(vm.eval(&retry).unwrap().values, [LEN.to_string()]);
        return;
    }
    run_allocation_children(
        "fixed_container_allocation_failures_leave_the_vm_usable",
        CHILD,
        &["string", "vector", "bytevector"],
    );
}

#[test]
fn host_container_import_recovers_from_allocation_failures() {
    const CHILD: &str = "PARROT_SCHEME_IMPORT_OOM_CHILD";
    const LEN: usize = 8193;
    if let Ok(kind) = std::env::var(CHILD) {
        let data = match allocation_mode(&kind) {
            "string" => Datum::String("中".repeat(LEN)),
            "bytevector" => Datum::Bytevector(vec![231; LEN]),
            "vector" => Datum::Vector(vec![Datum::Boolean(true); LEN]),
            "list" => Datum::list(vec![Datum::Boolean(true); LEN]),
            _ => unreachable!(),
        };
        let mut vm = Vm::default();
        let kept = vm.import_value(&Datum::Boolean(true), true).unwrap();
        THRESHOLD.store(LEN, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let attempt = vm.import_value(&data, true);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = attempt.expect_err("allocator should have refused the import");
        assert_eq!(error.kind, ErrorKind::Resource);
        check_diagnostic(&error, Some("Datum import buffer allocation failed"));
        assert!(FAILED_BYTES.load(Ordering::Relaxed) >= LEN);
        vm.collect_garbage();
        assert_eq!(vm.write_value(&kept).unwrap(), "#t");
        let retry = vm.import_value(&data, true).unwrap();
        assert_eq!(vm.export_value(&retry).unwrap(), data);
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        return;
    }
    run_allocation_children(
        "host_container_import_recovers_from_allocation_failures",
        CHILD,
        &["string", "vector", "list", "bytevector"],
    );
}

#[test]
fn input_port_snapshot_failure_preserves_position_and_session() {
    const CHILD: &str = "PARROT_SCHEME_INPUT_SNAPSHOT_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "input_port_snapshot_failure_preserves_position_and_session",
            CHILD,
            &["text", "binary"],
        );
        return;
    };
    let text = allocation_mode(&mode) == "text";
    const UNITS: usize = 8209;
    let mut vm = Vm::default();
    vm.register("arm-port-copy", |_| {
        EXACT_BYTES.store(UNITS * size_of::<u32>(), Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let (create, read, expected) = if text {
        (
            r"(open-string-input-port (make-string 8209 #\x))",
            "(get-string-n source 2)",
            r#"("xx" 3)"#,
        )
    } else {
        (
            "(open-bytevector-input-port (make-bytevector 8209 42))",
            "(get-bytevector-n source 2)",
            "(#vu8(42 42) 3)",
        )
    };
    vm.eval(&format!(
        "(define source {create}) (set-port-position! source 1)"
    ))
    .unwrap();
    let attempt = vm.eval(&format!("(arm-port-copy) {read}"));
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(
        FAILED_BYTES.load(Ordering::Relaxed),
        UNITS * size_of::<u32>()
    );
    check_diagnostic(&error, Some("Port snapshot allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(port-position source)").unwrap().values, ["1"]);
    assert_eq!(
        vm.eval(&format!("(list {read} (port-position source))"))
            .unwrap()
            .values,
        [expected]
    );
}

#[test]
fn string_ci_hash_avoids_large_folded_character_allocations() {
    const NAME: &str = "string_ci_hash_avoids_large_folded_character_allocations";
    const CHILD: &str = "PARROT_SCHEME_TEXT_HASH_CHILD";
    if std::env::var_os(CHILD).is_none() {
        run_container_children(NAME, CHILD, &["folded"]);
        return;
    }
    let mut vm = Vm::default();
    vm.eval(r"(define input (make-string 8209 #\x00df))")
        .unwrap();
    vm.register("guard-hash", |_| {
        THRESHOLD.store(4096, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<char>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let result = vm.eval("(guard-hash) (string-ci-hash input)");
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    let expected = (0..(2 * 8209)).fold(0u32, |hash, _| {
        hash.wrapping_mul(31).wrapping_add(u32::from(b's'))
    });
    assert_eq!(result.unwrap().values, [expected.to_string()]);
    assert_eq!(vm.eval("(string-length input)").unwrap().values, ["8209"]);
}

#[test]
fn unicode_case_output_failure_preserves_input_and_allows_retry() {
    const CHILD: &str = "PARROT_SCHEME_CASE_OUTPUT_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "unicode_case_output_failure_preserves_input_and_allows_retry",
            CHILD,
            &["upcase", "downcase", "titlecase", "foldcase"],
        );
        return;
    };
    let operation = allocation_mode(&mode);
    let mut vm = Vm::default();
    vm.eval(r"(define input (make-string 8209 #\x)) (define answer 'old)")
        .unwrap();
    let bytes = 8209 * size_of::<char>();
    vm.register("arm-case-output", move |_| {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<char>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let program = format!("(set! answer (string-{operation} input))");
    let attempt = vm.eval(&format!("(arm-case-output) {program}"));
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    check_diagnostic(&error, Some("Unicode case output allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(list answer (string-length input) (char->integer (string-ref input 8208)))")
            .unwrap()
            .values,
        ["(old 8209 120)"]
    );
    vm.eval(&program).unwrap();
    let expected = match operation {
        "upcase" => "(8209 88 88)",
        "titlecase" => "(8209 88 120)",
        _ => "(8209 120 120)",
    };
    assert_eq!(vm.eval("(list (string-length answer) (char->integer (string-ref answer 0)) (char->integer (string-ref answer 8208)))").unwrap().values, [expected]);
}

#[test]
fn normalization_workspace_failure_leaves_input_available_for_retry() {
    const CHILD: &str = "PARROT_SCHEME_NORMALIZATION_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "normalization_workspace_failure_leaves_input_available_for_retry",
            CHILD,
            &["nfd", "nfkd", "nfc", "nfkc", "nfc-output", "nfkc-output"],
        );
        return;
    };
    let operation = allocation_mode(&mode);
    let (form, chars) = match operation.strip_suffix("-output") {
        Some(form) => (form, 4096),
        None => (operation, 8209),
    };
    let bytes = chars * size_of::<char>();
    let mut vm = Vm::default();
    vm.eval(r"(define saved (make-string 8209 #\x)) (define answer #f)")
        .unwrap();
    vm.register("arm-normalization", move |_| {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<char>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let expr = format!("(string-normalize-{form} saved)");
    let attempt = vm.eval(&format!("(arm-normalization) (set! answer {expr})"));
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    let error = attempt.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Unicode normalization allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval(&format!(
            "(list answer (string-length saved) (string=? saved {expr}))"
        ))
        .unwrap()
        .values,
        ["(#f 8209 #t)"]
    );
}

#[test]
fn custom_input_stores_only_the_returned_prefix_and_recovers_growth_failure() {
    const CHILD: &str = "PARROT_SCHEME_CUSTOM_PREFIX_CHILD";
    const NAME: &str = "custom_input_stores_only_the_returned_prefix_and_recovers_growth_failure";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["binary-short", "text-short", "binary-full", "text-full"],
        );
        return;
    };
    let (kind, quantity) = allocation_mode(&mode).split_once('-').unwrap();
    let (constructor, reader, length) = match kind {
        "binary" => (
            "make-custom-binary-input-port",
            "get-bytevector-n",
            "bytevector-length",
        ),
        "text" => (
            "make-custom-textual-input-port",
            "get-string-n",
            "string-length",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.register("arm-prefix", |_| {
        EXACT_BYTES.store(1009 * size_of::<u32>(), Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let returned = if quantity == "short" { "1" } else { "n" };
    vm.eval(&format!(
        r#"(define first #t) (define armed #t)
        (define p ({constructor} "segments" (lambda (buf start n)
           (if first (begin (set! first #f) (when armed (arm-prefix)) {returned}) 0))
           #f #f #f))"#
    ))
    .unwrap();
    let expression = format!("({length} ({reader} p 1009))");
    let attempt = vm.eval(&expression);
    ACTIVE.store(false, Ordering::Relaxed);
    if quantity == "short" {
        assert_eq!(attempt.unwrap().values, ["1"]);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    } else {
        let error = attempt.unwrap_err();
        assert_eq!(
            FAILED_BYTES.load(Ordering::Relaxed),
            1009 * size_of::<u32>()
        );
        assert_eq!(error.kind, ErrorKind::Resource);
        check_diagnostic(&error, Some("Custom input buffer allocation failed"));
    }
    vm.try_collect_garbage().unwrap();
    vm.eval("(set! armed #f) (set! first #t)").unwrap();
    assert_eq!(
        vm.eval(&expression).unwrap().values,
        [if quantity == "short" { "1" } else { "1009" }]
    );
}

#[test]
fn port_read_into_writes_only_the_requested_destination_range() {
    const CHILD: &str = "PARROT_SCHEME_READ_INTO_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_container_children(
            "port_read_into_writes_only_the_requested_destination_range",
            CHILD,
            &["text", "binary"],
        );
        return;
    };
    let (size, alignment, setup, read, check) = match mode.as_str() {
        "binary" => (
            8209,
            align_of::<u8>(),
            "(define p (open-bytevector-input-port #vu8(40 41 42))) (define out (make-bytevector 8209 99))",
            "(get-bytevector-n! p out 8206 2)",
            "(list (bytevector-u8-ref out 8205) (bytevector-u8-ref out 8206) (bytevector-u8-ref out 8207) (bytevector-u8-ref out 8208) (port-position p))",
        ),
        "text" => (
            8209 * size_of::<char>(),
            align_of::<char>(),
            r#"(define p (open-string-input-port "()*")) (define out (make-string 8209 #\c))"#,
            "(get-string-n! p out 8206 2)",
            "(list (char->integer (string-ref out 8205)) (char->integer (string-ref out 8206)) (char->integer (string-ref out 8207)) (char->integer (string-ref out 8208)) (port-position p))",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval(setup).unwrap();
    vm.register("arm-destination-copy", move |_| {
        EXACT_BYTES.store(size, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let result = vm.eval(&format!("(arm-destination-copy) {read}"));
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert_eq!(result.unwrap().values, ["2"]);
    assert_eq!(vm.eval(check).unwrap().values, ["(99 40 41 99 2)"]);
}

#[test]
fn port_buffer_failure_preserves_input_and_read_position() {
    const CHILD: &str = "PARROT_SCHEME_PORT_BUFFER_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "port_buffer_failure_preserves_input_and_read_position",
            CHILD,
            &["open-binary", "read-binary", "read-text"],
        );
        return;
    };
    const COUNT: usize = 8209;
    let mode = allocation_mode(&mode);
    let (size, alignment, setup, operation, retry) = match mode {
        "open-binary" => (
            COUNT * size_of::<u32>(),
            align_of::<u32>(),
            "(define src (make-bytevector 8209 42))",
            "(open-bytevector-input-port src)",
            "(let ((p (open-bytevector-input-port src))) (bytevector-u8-set! src 0 0) (get-u8 p))",
        ),
        "read-binary" => (
            COUNT,
            align_of::<u8>(),
            "(define src (open-bytevector-input-port (make-bytevector 8222 42))) (set-port-position! src 3)",
            "(get-bytevector-n src 8209)",
            "(and (= (port-position src) 3) (let ((b (get-bytevector-n src 8209))) (and (= (port-position src) 8212) (= (bytevector-length b) 8209) (bytevector-u8-ref b 8208))))",
        ),
        "read-text" => (
            COUNT * size_of::<char>(),
            align_of::<char>(),
            r"(define src (open-string-input-port (make-string 8222 #\*))) (set-port-position! src 3)",
            "(get-string-n src 8209)",
            "(and (= (port-position src) 3) (let ((s (get-string-n src 8209))) (and (= (port-position src) 8212) (= (string-length s) 8209) (char->integer (string-ref s 8208)))))",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval(setup).unwrap();
    vm.register("arm-port-buffer", move |_| {
        EXACT_BYTES.store(size, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let failed = vm.eval(&format!("(arm-port-buffer) {operation}"));
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    let error = failed.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Port buffer allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval(retry).unwrap().values, ["42"]);
}

#[test]
fn utf_conversion_growth_failure_preserves_input_and_session() {
    const CHILD: &str = "PARROT_SCHEME_UTF_CONVERSION_OOM_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            "utf_conversion_growth_failure_preserves_input_and_session",
            CHILD,
            &[
                "encode8", "encode16", "encode32", "decode8", "decode16", "decode32",
            ],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    let encode = mode.starts_with("encode");
    let width: usize = mode
        .trim_start_matches("encode")
        .trim_start_matches("decode")
        .parse()
        .unwrap();
    let endian = if width == 8 { "" } else { " 'big" };
    let mut vm = Vm::default();
    vm.eval(&format!(
        "(define text (make-string 8193 #\\A)) (define octets (string->utf{width} text{endian})) (define answer #f)"
    )).unwrap();
    let conversion = if encode {
        format!("(string->utf{width} text{endian})")
    } else {
        format!("(utf{width}->string octets{endian})")
    };
    vm.register("arm-utf-growth", |_| {
        EXACT_BYTES.store(8192, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let failed = vm.eval(&format!("(arm-utf-growth) (set! answer {conversion})"));
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 8192);
    let error = failed.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("UTF conversion allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("answer").unwrap().values, ["#f"]);
    let reference = if encode { "octets" } else { "text" };
    assert_eq!(
        vm.eval(&format!("(equal? {reference} {conversion})"))
            .unwrap()
            .values,
        ["#t"]
    );
}

#[test]
fn multiple_custom_chunks_use_one_recoverable_result_allocation() {
    const CHILD: &str = "PARROT_SCHEME_CUSTOM_JOIN_CHILD";
    const NAME: &str = "multiple_custom_chunks_use_one_recoverable_result_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["binary-old", "text-old", "binary-result", "text-result"],
        );
        return;
    };
    let (kind, allocation) = allocation_mode(&mode).split_once('-').unwrap();
    let (constructor, read, put, get, size, marker) = match kind {
        "text" => (
            "make-custom-textual-input-port",
            "get-string-n",
            "string-set!",
            "string-ref",
            "string-length",
            "(integer->char calls)",
        ),
        "binary" => (
            "make-custom-binary-input-port",
            "get-bytevector-n",
            "bytevector-u8-set!",
            "bytevector-u8-ref",
            "bytevector-length",
            "calls",
        ),
        _ => unreachable!(),
    };
    let (width, alignment) = if kind == "binary" {
        (1, 1)
    } else {
        (size_of::<char>(), align_of::<char>())
    };
    let (bytes, alignment) = if allocation == "old" {
        (8192, align_of::<u32>())
    } else {
        (2053 * width, alignment)
    };
    let mut vm = Vm::default();
    vm.register("arm-join", move |_| {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let inspect = if kind == "text" {
        format!("(char->integer ({get} data i))")
    } else {
        format!("({get} data i)")
    };
    vm.eval(&format!(
        r#"(define (read-parts armed)
        (define calls -1)
        (define p ({constructor} "join" (lambda (buf start n)
          (set! calls (+ calls 1))
          (if (> calls 3) (begin (when armed (arm-join)) 0)
              (begin ({put} buf start {marker}) (if (= calls 3) 5 n)))) #f #f #f))
        ({read} p 1)
        (let ((data ({read} p 4090)))
          (cons ({size} data) (map (lambda (i) {inspect}) '(0 1024 2048)))))"#
    ))
    .unwrap();
    let attempt = vm.eval("(read-parts #t)");
    ACTIVE.store(false, Ordering::Relaxed);
    if allocation == "old" {
        assert_eq!(attempt.unwrap().values, ["(2053 1 2 3)"]);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    } else {
        let error = attempt.unwrap_err();
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
        assert_eq!(error.kind, ErrorKind::Resource);
        check_diagnostic(&error, Some("Custom read result allocation failed"));
    }
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(read-parts #f)").unwrap().values, ["(2053 1 2 3)"]);
}

#[test]
fn textual_position_preserves_pending_input_after_allocation_failure() {
    const CHILD: &str = "PARROT_SCHEME_POSITION_SNAPSHOT_CHILD";
    const NAME: &str = "textual_position_preserves_pending_input_after_allocation_failure";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["save", "seek"]);
        return;
    };
    let save = allocation_mode(&mode) == "save";
    let bytes = 5 * size_of::<u32>();
    let mut vm = Vm::default();
    vm.register("arm-position", move |_| {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    // Interrupt the reader's lookahead through "#!r6rs" after five characters.
    // The port now has six buffered characters, one consumed and five unread.
    vm.eval(
        r#"(define index 0) (define interrupt #t) (define armed #f)
        (define p (make-custom-textual-input-port "position"
          (lambda (buf start count)
            (when (and interrupt (= index 6)) (raise 'pause))
            (if (= index 8) 0
                (begin (string-set! buf start (string-ref "A#!r6rsZ" index))
                       (set! index (+ index 1)) 1)))
          (lambda () (when armed (arm-position)) index)
          (lambda (where) (set! index where) (when armed (arm-position))) #f))
        (get-char p)
        (guard (c ((eq? c 'pause) #t)) (get-datum p))
        (set! interrupt #f)"#,
    )
    .unwrap();
    assert_eq!(vm.eval("index").unwrap().values, ["6"]);
    if !save {
        vm.eval("(define saved (port-position p)) (get-string-n p 7)")
            .unwrap();
    }
    let command = if save {
        "(port-position p)"
    } else {
        "(set-port-position! p saved)"
    };
    vm.eval("(set! armed #t)").unwrap();
    let attempt = vm.eval(command);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Port snapshot allocation failed"));
    vm.eval("(set! armed #f)").unwrap();
    if save {
        vm.eval("(define saved (port-position p))").unwrap();
    }
    vm.try_collect_garbage().unwrap();
    vm.eval("(set-port-position! p saved)").unwrap();
    assert_eq!(
        vm.eval("(get-string-n p 7)").unwrap().values,
        ["\"#!r6rsZ\""]
    );
}

#[test]
fn custom_duplex_constructor_recovers_with_existing_port_intact() {
    use std::collections::VecDeque;
    const NAME: &str = "custom_duplex_constructor_recovers_with_existing_port_intact";
    const CHILD: &str = "PARROT_SCHEME_CUSTOM_CONSTRUCTOR_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["cursor", "handlers"]);
        return;
    };
    let (bytes, diagnostic) = match allocation_mode(&mode) {
        "cursor" => (
            size_of::<(u64, u64, bool, VecDeque<u64>, VecDeque<usize>)>(),
            "Port cursor allocation failed",
        ),
        "handlers" => (
            5 * size_of::<(usize, &str)>(),
            "Port snapshot allocation failed",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.register("arm-cursor", move |_| {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(false))
    })
    .unwrap();
    vm.eval(
        r#"(define prior (open-string-input-port "ab"))
        (define (open-duplex arm?)
          (make-custom-textual-input/output-port "duplex"
            (lambda (s i n) 0) (lambda (s i n) n)
            (lambda () 17) (lambda (pos) (values))
            (if arm? (arm-cursor) #f)))"#,
    )
    .unwrap();
    let attempt = vm.eval("(open-duplex #t)");
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some(diagnostic));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(char->integer (get-char prior))").unwrap().values,
        ["97"]
    );
    assert_eq!(
        vm.eval(
            "(define p (open-duplex #f)) (put-char p #\\x)
        (set-port-position! p (port-position p)) (eof-object? (get-char p))"
        )
        .unwrap()
        .values,
        ["#t"]
    );
}

fn allocation_mode(kind: &str) -> &str {
    if let Some(kind) = kind.strip_suffix(":persistent") {
        PERSISTENT.store(true, Ordering::Relaxed);
        kind
    } else {
        kind
    }
}

#[test]
fn list_conversion_buffer_failure_preserves_spine_and_binding() {
    const CHILD: &str = "PARROT_SCHEME_LIST_CONVERSION_OOM";
    const NAME: &str = "list_conversion_buffer_failure_preserves_spine_and_binding";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["string", "bytes"]);
        return;
    };
    const LEN: usize = 1021;
    let (item, convert, inspect, width) = match allocation_mode(&mode) {
        "string" => ("#\\x", "list->string", "string-length", size_of::<char>()),
        "bytes" => ("17", "u8-list->bytevector", "bytevector-length", 1),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval(&format!("(define xs (let loop ((n {LEN}) (xs '())) (if (= n 0) xs (loop (- n 1) (cons {item} xs))))) (define out 'old)")).unwrap();
    let program = format!("(set! out ({convert} xs))");
    vm.start(&program).unwrap();
    EXACT_BYTES.store(LEN * width, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = loop {
        match vm.run_slice(1) {
            Err(error) => break error,
            Ok(parrot_scheme_rust::RunState::Yielded) => (),
            Ok(_) => panic!("expected conversion allocation failure"),
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), LEN * width);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Sequence buffer allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(list out (length xs))").unwrap().values,
        ["(old 1021)"]
    );
    vm.eval(&program).unwrap();
    assert_eq!(
        vm.eval(&format!("({inspect} out)")).unwrap().values,
        ["1021"]
    );
}

fn check_diagnostic(error: &parrot_scheme_rust::Error, expected: Option<&str>) {
    if PERSISTENT.load(Ordering::Relaxed) {
        assert!(LATER_DENIALS.load(Ordering::Relaxed) > 0);
        assert!(error.message.is_empty());
    } else if let Some(expected) = expected {
        assert_eq!(error.message, expected);
    }
}

fn run_allocation_children(test: &str, variable: &str, kinds: &[&str]) {
    let cases: Vec<_> = kinds
        .iter()
        .flat_map(|kind| [kind.to_string(), format!("{kind}:persistent")])
        .collect();
    let names: Vec<_> = cases.iter().map(String::as_str).collect();
    run_container_children(test, variable, &names);
}

fn run_container_children(test: &str, variable: &str, kinds: &[&str]) {
    let mut problems = Vec::new();
    for &kind in kinds {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .env(variable, kind)
            .output()
            .unwrap();
        if !output.status.success() {
            problems.push(format!(
                "{kind}: {} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn heap_slot_allocation_failure_is_atomic_and_vm_recovers() {
    const CHILD: &str = "PARROT_SCHEME_HEAP_OOM_CHILD";
    if let Ok(threshold) = std::env::var(CHILD) {
        run(threshold.parse().unwrap());
        return;
    }
    for threshold in [16384, 65536, 262144] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "heap_slot_allocation_failure_is_atomic_and_vm_recovers",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, threshold.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "threshold {threshold}: {:?}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}

#[test]
fn heap_growth_recovers_from_persistent_allocation_failure() {
    const CHILD: &str = "PARROT_SCHEME_PERSISTENT_HEAP_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_container_children(
            "heap_growth_recovers_from_persistent_allocation_failure",
            CHILD,
            &["slots", "index-once", "index-persistent"],
        );
        return;
    };
    match mode.as_str() {
        "slots" => run_growth(65536, false, true),
        "index-once" => run_growth(8192, true, false),
        "index-persistent" => run_growth(8192, true, true),
        _ => unreachable!(),
    }
}

#[test]
fn cancelled_source_admission_survives_each_diagnostic_allocation() {
    use parrot_scheme_rust::{Cancellation, DatumReader, Limits};
    const NAME: &str = "cancelled_source_admission_survives_each_diagnostic_allocation";
    const CHILD: &str = "PARROT_SCHEME_CANCEL_ADMISSION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "prepare1", "prepare2", "prepare3", "prepare4", "inspect1", "inspect2", "inspect3",
                "inspect4", "text1", "text2", "text3", "text4", "utf81", "utf82", "utf83", "utf84",
            ],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    let (entry, ordinal) = mode.split_at(mode.len() - 1);
    let ordinal: usize = ordinal.parse().unwrap();
    let name = "取消输入.ss".to_owned();
    let token = Cancellation::default();
    let mut vm = Vm::default();
    vm.eval("(define retained 41)").unwrap();
    vm.set_cancellation(token.clone()).unwrap();
    token.cancel();
    let limits = Limits::default();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = match entry {
        "prepare" => vm.prepare_named(&name, "0").err().unwrap(),
        "inspect" => vm.inspect_input(&name, "0").err().unwrap(),
        "text" => DatumReader::with_cancellation(name, "0", limits, token)
            .err()
            .unwrap(),
        "utf8" => DatumReader::from_utf8_with_cancellation(name, b"0", limits, token)
            .err()
            .unwrap(),
        _ => unreachable!(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.offset, Some(0));
    assert!(error.span.is_none());
    assert_eq!(
        error.message,
        if ordinal == 1 {
            ""
        } else {
            "Evaluation cancelled"
        }
    );
    vm.set_cancellation(Cancellation::default()).unwrap();
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}

#[test]
fn reader_limits_and_discarded_input_survive_diagnostic_denial() {
    use parrot_scheme_rust::{DatumReader, Limits};
    use std::num::NonZeroUsize;
    const NAME: &str = "reader_limits_and_discarded_input_survive_diagnostic_denial";
    const CHILD: &str = "PARROT_SCHEME_INPUT_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["source", "depth", "nodes", "discard"]);
        return;
    };
    let mode = allocation_mode(&mode);
    let (kind, message) = match mode {
        "source" => (ErrorKind::Restriction, "Source exceeds byte limit"),
        "depth" => (ErrorKind::Restriction, "Datum nesting limit exceeded"),
        "nodes" => (ErrorKind::Resource, "Syntax node limit exceeded"),
        "discard" => (ErrorKind::State, "Submission failed"),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval("(define retained 41)").unwrap();
    let mut sub = vm.prepare_named("discard.ss", "(set! retained 0)").unwrap();
    assert!(sub.discard_slice(NonZeroUsize::MAX).is_ready());
    let limits = Limits {
        syntax_depth: 1,
        syntax_nodes: 3,
        ..Limits::default()
    };
    let mut reader = DatumReader::new(
        "limits.ss",
        if mode == "depth" { "((1))" } else { "(1 2 3)" },
        limits,
    )
    .unwrap();
    let tiny = Limits {
        source_bytes: 1,
        ..Limits::default()
    };
    EXACT_BYTES.store(message.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = match mode {
        "discard" => sub.read_slice(NonZeroUsize::MIN).unwrap_err(),
        "source" => parrot_scheme_rust::read("123", &tiny).unwrap_err(),
        _ => reader.read_next().unwrap_err(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    drop(sub);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), message.len());
    assert_eq!(error.kind, kind);
    assert!(error.message.is_empty());
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}

#[test]
fn numeric_reader_diagnostic_denial_preserves_the_host_vm() {
    use std::num::NonZeroUsize;
    const NAME: &str = "numeric_reader_diagnostic_denial_preserves_the_host_vm";
    const CHILD: &str = "PARROT_SCHEME_NUMERIC_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "prefix",
                "digits",
                "nonfinite",
                "width",
                "exponent",
                "magnitude",
            ],
        );
        return;
    };
    let (literal, kind, message) = match allocation_mode(&mode) {
        "prefix" => ("#e#i1", ErrorKind::Reader, "Invalid numeric prefix"),
        "digits" => ("1q", ErrorKind::Reader, "Invalid number syntax"),
        "nonfinite" => (
            "#e+inf.0",
            ErrorKind::Reader,
            "Invalid exact nonfinite number",
        ),
        "width" => (
            "#e1.2|1048576",
            ErrorKind::Restriction,
            "Exact result exceeds the supported rational size",
        ),
        "exponent" => (
            "#e1e99999999999999999999999999999",
            ErrorKind::Restriction,
            "Decimal exponent exceeds representable range",
        ),
        "magnitude" => (
            "#e1e900000",
            ErrorKind::Restriction,
            "Decimal magnitude exceeds exact number limit",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::new(parrot_scheme_rust::Limits {
        number_bits: 65_536,
        ..Default::default()
    })
    .unwrap();
    vm.eval("(define retained 41)").unwrap();
    let normal = vm
        .prepare_named("numeric.ss", literal)
        .unwrap()
        .read_slice(NonZeroUsize::MAX)
        .unwrap_err();
    assert_eq!(normal.kind, kind);
    assert_eq!(normal.message, message);
    let mut submission = vm.prepare_named("numeric.ss", literal).unwrap();
    EXACT_BYTES.store(message.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let observed = submission.read_slice(NonZeroUsize::MAX);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = observed.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), message.len());
    assert_eq!(error.kind, kind);
    assert!(error.message.is_empty());
    drop(submission);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}

#[test]
fn decimal_conversion_recovers_from_rejected_magnitude_growth() {
    use std::num::NonZeroUsize;
    const NAME: &str = "decimal_conversion_recovers_from_rejected_magnitude_growth";
    const CHILD: &str = "PARROT_SCHEME_DECIMAL_INPUT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["first", "growth", "hex-first", "hex-growth", "octal-gap"],
        );
        return;
    };
    let (words, source) = match allocation_mode(&mode) {
        "first" => (2, "9".repeat(2048)),
        "growth" => (8, "9".repeat(2048)),
        "hex-first" => (4, format!("#x{}", "f".repeat(2046))),
        "hex-growth" => (8, format!("#x{}", "f".repeat(2046))),
        // A nonzero word after 1024 zero bits fills a gap in the magnitude.
        "octal-gap" => (
            1023 / usize::BITS as usize + 1,
            format!("#o{}1{}", "0".repeat(1704), "0".repeat(341)),
        ),

        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval("(define retained 41)").unwrap();
    let mut sub = vm.prepare_named("decimal.ss", &source).unwrap();
    for _ in 0..9 {
        assert!(sub.read_slice(NonZeroUsize::MIN).unwrap().is_pending());
    }
    let bytes = words * size_of::<usize>();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(std::mem::align_of::<usize>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let read = sub.read_slice(NonZeroUsize::MAX);
    ACTIVE.store(false, Ordering::Relaxed);
    let err = read.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert_eq!(err.kind, ErrorKind::Resource);
    check_diagnostic(&err, Some("Exact number storage allocation failed"));
    drop(sub);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ retained 1)").unwrap().values, ["42"]);
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn mixed_number_inputs_recover_at_every_reader_allocation() {
    use std::num::NonZeroUsize;

    const CHILD: &str = "PARROT_SCHEME_MIXED_INPUT_OOM";
    const NAME: &str = "mixed_number_inputs_recover_at_every_reader_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "fraction",
                "small-numerator",
                "coprime-wide-denominator",
                "zero-wide-denominator",
                "equal-wide-parts",
                "width-dyadic",
                "width-positive",
                "width-negative",
                "width-inexact",
                "width-subnormal",
                "direct-small-positive",
                "direct-small-negative",
                "direct-compound-positive",
                "direct-compound-negative",
                "short-positive-exponent",
                "short-negative-exponent",
                "wide-coprime",
                "wide-common-word",
                "wide-common-factor",
                "wide-power-of-two",
                "complex",
                "exponent",
                "overflow",
                "alternate",
                "point",
            ],
        );
        return;
    };
    let digits = "9".repeat(1024);
    let source = match allocation_mode(&mode) {
        "fraction" => format!("-{digits}/3"),
        "small-numerator" => format!("-3/{digits}"),
        "coprime-wide-denominator" => format!("2/{digits}"),
        "zero-wide-denominator" => format!("0/{digits}"),
        "equal-wide-parts" => format!("-{digits}/{digits}"),
        "width-dyadic" => String::from("#e1.5|65536"),
        "width-positive" => String::from("#e9.87e333|130"),
        "width-negative" => String::from("#e-31.25e-72|137"),
        "width-inexact" => String::from("3.14159265358979323846264338327950288|49"),
        "width-subnormal" => String::from("-3.125e-320|17"),
        "direct-small-positive" => String::from("#e-25e+80"),
        "direct-small-negative" => String::from("#e-25s-80"),
        "direct-compound-positive" => String::from("#e1e+4096+3i"),
        "direct-compound-negative" => String::from("#e25s-4096-3i"),
        "short-positive-exponent" => String::from("#e25e+4096"),
        "short-negative-exponent" => String::from("#e25s-4096"),
        "wide-coprime" => format!("-{digits}/{}8", &digits[1..]),
        "wide-common-word" => format!("{digits}3/{digits}9"),
        "wide-common-factor" => format!("#x-1{0}1/3{0}3", "0".repeat(256)),
        "wide-power-of-two" => format!("#x-3{0}/5{0}", "0".repeat(256)),
        "complex" => format!("{digits}+2i"),
        "exponent" => format!("#e{digits}e-5"),
        "overflow" => format!("{digits}e+999"),
        "alternate" => format!("{digits}s+999"),
        "point" => format!("#e-{digits}.125"),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.eval("(define anchored 41)").unwrap();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    let mut index = 0;
    let mut count = 0;
    loop {
        let mut input = vm.prepare_named("mixed.ss", &source).unwrap();
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = loop {
            match input.read_slice(NonZeroUsize::MIN) {
                Ok(std::task::Poll::Pending) => continue,
                result => break result,
            }
        };
        while input.discard_slice(NonZeroUsize::MIN).is_pending() {}
        drop(input);
        ACTIVE.store(false, Ordering::Relaxed);
        if index == 0 {
            assert!(result.unwrap().is_ready());
            count = PRINT_ALLOCATION.load(Ordering::Relaxed);
            assert!(count > 0);
        } else {
            assert!(
                FAILED_BYTES.load(Ordering::Relaxed) > 0,
                "{mode} at {index}"
            );
            assert_eq!(
                result.unwrap_err().kind,
                ErrorKind::Resource,
                "{mode} at {index}"
            );
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(+ anchored 1)").unwrap().values, ["42"]);
        if index == count {
            break;
        }
        index += 1;
    }
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn numeric_projection_and_exactness_recover_at_each_call_allocation() {
    const NAME: &str = "numeric_projection_and_exactness_recover_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_PROJECTION_ALLOCATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "real",
                "imag",
                "exact",
                "alias",
                "subnormal",
                "largest",
                "zero-wide",
                "zero-real",
            ],
        );
        return;
    };
    let wide = "1208925819614629174706179/1208925819614629174706177-1208925819614629174706181/1208925819614629174706179i";
    let (op, literal, expected) = match allocation_mode(&mode) {
        "real" => (
            "real-part",
            wide,
            "1208925819614629174706179/1208925819614629174706177",
        ),
        "imag" => (
            "imag-part",
            wide,
            "-1208925819614629174706181/1208925819614629174706179",
        ),
        "exact" => ("exact", wide, wide),
        "alias" => ("inexact->exact", wide, wide),
        "subnormal" => ("exact", "5e-324", "(/ 1 (expt 2 1074))"),
        "largest" => (
            "exact",
            "1.7976931348623157e+308",
            "(* (- (expt 2 53) 1) (expt 2 971))",
        ),
        "zero-wide" => ("expt", wide, "0"),
        "zero-real" => (
            "expt",
            "1208925819614629174706179/1208925819614629174706177",
            "0",
        ),
        _ => unreachable!(),
    };
    let operands = if op == "expt" { "0 input" } else { "input" };
    let program = format!("(set! saved ({op} {operands}))");
    let init = format!("(define input {literal}) (define saved 'original)");
    let check = format!("(and (exact? saved) (= saved {expected}) (= input {literal}))");
    check_call_recovery(op, &init, &program, "(eq? saved 'original)", &check);
}

#[test]
fn exact_zero_ordering_recovers_at_each_call_allocation() {
    const NAME: &str = "exact_zero_ordering_recovers_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_ZERO_ORDER_ALLOCATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "zero-pos",
                "pos-zero",
                "zero-neg",
                "neg-zero",
                "positive-float-zero",
                "float-zero-positive",
                "negative-float-zero",
                "float-zero-negative",
            ],
        );
        return;
    };
    let positive = "1208925819614629174706179/1208925819614629174706177";
    let negative = "-1208925819614629174706179/1208925819614629174706177";
    let (left, right, expected) = match allocation_mode(&mode) {
        "zero-pos" => ("0", positive, "#t"),
        "pos-zero" => (positive, "0", "#f"),
        "zero-neg" => ("0", negative, "#f"),
        "neg-zero" => (negative, "0", "#t"),
        "positive-float-zero" => (positive, "0.0", "#f"),
        "float-zero-positive" => ("0.0", positive, "#t"),
        "negative-float-zero" => (negative, "-0.0", "#t"),
        "float-zero-negative" => ("-0.0", negative, "#f"),
        _ => unreachable!(),
    };
    let init = format!("(define left {left}) (define right {right}) (define saved 'original)");
    let check = format!("(and (eq? saved {expected}) (= left {left}) (= right {right}))");
    check_call_recovery(
        "<",
        &init,
        "(set! saved (< left right))",
        "(eq? saved 'original)",
        &check,
    );
}

fn check_call_recovery(op: &str, init: &str, program: &str, unchanged: &str, check: &str) -> usize {
    check_call_recovery_observing(op, init, program, unchanged, check, |_| {})
}

fn check_call_recovery_observing(
    op: &str,
    init: &str,
    program: &str,
    unchanged: &str,
    check: &str,
    mut observe: impl FnMut(&parrot_scheme_rust::Error),
) -> usize {
    use parrot_scheme_rust::RunState;

    let call = format!("CALL {op}");
    let mut count = 0;
    let mut first_slice_allocations = 0;
    let mut index = 0;
    loop {
        let mut vm = Vm::default();
        vm.eval(init).unwrap();
        vm.start(program).unwrap();
        for _ in 0..64 {
            if vm.debug_event().operation == call {
                break;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        assert_eq!(vm.debug_event().operation, call);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(index, Ordering::Relaxed);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        // Debug-event construction allocates. Observe the next call only while injection is off.
        let mut first_slice = true;
        let result = loop {
            ACTIVE.store(true, Ordering::Relaxed);
            let result = vm.run_slice(1);
            ACTIVE.store(false, Ordering::Relaxed);
            if index == 0 && first_slice {
                first_slice_allocations = PRINT_ALLOCATION.load(Ordering::Relaxed);
            }
            first_slice = false;
            if !matches!(result, Ok(RunState::Yielded)) || vm.debug_event().operation != call {
                break result;
            }
        };
        if index == 0 {
            assert!(matches!(result.unwrap(), RunState::Yielded));
            count = PRINT_ALLOCATION.load(Ordering::Relaxed);
            while matches!(vm.run_slice(16).unwrap(), RunState::Yielded) {}
        } else {
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            let error = result.unwrap_err();
            observe(&error);
            assert_eq!(error.kind, ErrorKind::Resource);
            assert_eq!(vm.eval(unchanged).unwrap().values, ["#t"]);
            vm.try_collect_garbage().unwrap();
            vm.eval(program).unwrap();
        }
        assert_eq!(vm.eval(check).unwrap().values, ["#t"]);
        if index == count {
            let resumed = count - first_slice_allocations;
            println!("{op}: {count} allocations, {resumed} after the first slice");
            return resumed;
        }
        index += 1;
    }
}

#[test]
fn list_search_recovers_at_each_allocation_including_resumed_comparisons() {
    const NAME: &str = "list_search_recovers_at_each_allocation_including_resumed_comparisons";
    const CHILD: &str = "PARROT_SCHEME_LIST_SEARCH_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["member", "assoc"]);
        return;
    };
    let op = allocation_mode(&mode);
    let init = "(define (key last) (append (vector->list (make-vector 80 1)) (list last)))
                (define needle (key 2)) (define other (key 3))
                (define tail (list needle)) (define entry (cons needle 42))
                (define xs (cons other tail)) (define alist (list (cons other 0) entry))
                (define saved 'original)";
    let (program, expected) = match op {
        "member" => ("(set! saved (member needle xs))", "(eq? saved tail)"),
        "assoc" => ("(set! saved (assoc needle alist))", "(eq? saved entry)"),
        _ => unreachable!(),
    };
    let unchanged = "(and (eq? saved 'original) (eq? (cdr xs) tail)
                          (eq? (cadr alist) entry) (eq? (car entry) needle)
                          (= (list-ref needle 80) 2) (= (list-ref other 80) 3))";
    let resumed_allocations = check_call_recovery(op, init, program, unchanged, expected);
    assert!(resumed_allocations > 0);
}

#[test]
fn standard_library_selection_survives_allocator_denial() {
    use parrot_scheme_rust::LibrarySet;
    const CHILD: &str = "PARROT_SCHEME_LIBRARY_SELECTION";
    const NAME: &str = "standard_library_selection_survives_allocator_denial";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["selection", "invalid"]);
        return;
    };
    let names = LibrarySet::default().names();
    if allocation_mode(&mode) == "invalid" {
        ACTIVE.store(true, Ordering::Relaxed);
        let result = LibrarySet::only(&["base", "missing"]);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Library);
        assert!(error.message.is_empty());
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(LibrarySet::only(&["lists"]).unwrap().contains("lists"));
        return;
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let explicit = LibrarySet::only(&names);
    let copy = explicit.as_ref().ok().cloned();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    let explicit = explicit.unwrap();
    assert_eq!(explicit, copy.unwrap());
    assert!(!explicit.is_full());
    assert_eq!(explicit.names(), names);
    assert_ne!(explicit, LibrarySet::default());
}

#[test]
fn exact_quotients_round_without_allocator_access() {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    use parrot_scheme_rust::Number;
    const NAME: &str = "exact_quotients_round_without_allocator_access";
    const CHILD: &str = "PARROT_SCHEME_QUOTIENT_ROUNDING";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["midpoint"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "midpoint");
    // Both normalized high words are insufficient at these midpoint neighbours.
    let odd = (BigInt::from(1) << 511usize) + 3;
    let midpoint: BigInt = &odd * ((1u64 << 53) + 1);
    let denominator: BigInt = &odd << 53usize;
    for offset in [-1i32, 0, 1] {
        let value = Number::Exact(BigRational::new(&midpoint + offset, denominator.clone()));
        let expected = 1.0f64.to_bits() + u64::from(offset > 0);
        ACTIVE.store(true, Ordering::Relaxed);
        let actual = value.as_f64().to_bits();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
        assert_eq!(actual, expected);
    }
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn failed_bytevector_calls_leave_the_destination_unchanged() {
    const NAME: &str = "failed_bytevector_calls_leave_the_destination_unchanged";
    const CHILD: &str = "PARROT_SCHEME_BYTEVECTOR_WRITE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["single", "double", "unsigned", "copy"]);
        return;
    };
    let (op, expr, expected) = match allocation_mode(&mode) {
        "single" => (
            "bytevector-ieee-single-native-set!",
            "buf 0 q",
            "(= (bytevector-u32-native-ref buf 0) 1065353216)",
        ),
        "double" => (
            "bytevector-ieee-double-set!",
            "buf 0 q (endianness big)",
            "(= (bytevector-u64-ref buf 0 (endianness big)) 4607182418800017408)",
        ),
        "unsigned" => (
            "bytevector-u32-native-set!",
            "buf 0 17",
            "(= (bytevector-u32-native-ref buf 0) 17)",
        ),
        "copy" => (
            "bytevector-copy!",
            "src 0 buf 0 8",
            "(bytevector=? buf src)",
        ),
        _ => unreachable!(),
    };
    let init = "(define buf (make-bytevector 8 42)) (define src (make-bytevector 8 17)) (define q (/ (+ (expt 2 128) 1) (expt 2 128)))";
    check_call_recovery(
        op,
        init,
        &format!("(begin ({op} {expr}) #t)"),
        "(bytevector=? buf (make-bytevector 8 42))",
        expected,
    );
}

#[test]
#[ignore = "upstream num-bigint 0.4.8 BigUint::new performs an infallible Vec<u64> allocation on 64-bit targets"]
fn integer_field_reads_recover_at_each_allocation() {
    const NAME: &str = "integer_field_reads_recover_at_each_allocation";
    const CHILD: &str = "PARROT_SCHEME_BYTEVECTOR_READ";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["unsigned", "signed", "list", "ieee"]);
        return;
    };
    let (op, args, expected) = match allocation_mode(&mode) {
        "unsigned" => (
            "bytevector-uint-ref",
            "buf 1 (endianness little) 65",
            "(= saved (magnitude 65))",
        ),
        "signed" => (
            "bytevector-sint-ref",
            "buf 1 (endianness big) 65",
            "(= saved (- (magnitude 65) (expt 256 65)))",
        ),
        "list" => (
            "bytevector->sint-list",
            "buf (endianness little) 33",
            "(let ((n (- (magnitude 33) (expt 256 33)))) (equal? saved (list n n)))",
        ),
        "ieee" => (
            "bytevector-ieee-double-native-ref",
            "buf 0",
            "(let ((out (make-bytevector 8))) (bytevector-ieee-double-native-set! out 0 saved) (= (bytevector-u64-native-ref out 0) (magnitude 8)))",
        ),
        _ => unreachable!(),
    };
    let init = "(define saved 'old) (define buf (make-bytevector 66 170)) (define (magnitude n) (* 170 (/ (- (expt 256 n) 1) 255)))";
    check_call_recovery(
        op,
        init,
        &format!("(set! saved ({op} {args}))"),
        "(and (eq? saved 'old) (bytevector=? buf (make-bytevector 66 170)))",
        expected,
    );
}

#[test]
fn reading_cached_print_failure_recovers_when_copying_the_diagnostic_is_refused() {
    const NAME: &str =
        "reading_cached_print_failure_recovers_when_copying_the_diagnostic_is_refused";
    const CHILD: &str = "PARROT_SCHEME_CACHED_PRINT_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["message"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "message");
    let mut vm = Vm::default();
    let result = vm.eval("(values 1 (string->symbol \"\") 2)").unwrap();
    let expected = result.printed_values().nth(1).unwrap().unwrap_err();
    assert_eq!(expected.kind, ErrorKind::Assertion);
    assert!(!expected.message.is_empty());
    EXACT_BYTES.store(expected.message.len(), Ordering::Relaxed);
    let mut values = result.printed_values();
    assert_eq!(values.next().unwrap().unwrap(), "1");
    ACTIVE.store(true, Ordering::Relaxed);
    let refused = values.next().unwrap();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), expected.message.len());
    let retained = refused.unwrap_err();
    assert_eq!(retained.kind, expected.kind);
    assert_eq!(retained.offset, expected.offset);
    assert_eq!(values.next().unwrap().unwrap(), "2");
    assert!(values.next().is_none());
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        result.printed_values().nth(1).unwrap().unwrap_err(),
        expected
    );
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[cfg(feature = "std")]
#[test]
fn completed_host_result_reads_recover_at_each_allocation() {
    use parrot_scheme_rust::{AwaitError, Engine, EngineConfig, Error, Evaluation, SchemeExecutor};
    use std::time::Duration;

    const CHILD: &str = "PARROT_SCHEME_HOST_RESULT_READ";
    const NAME: &str = "completed_host_result_reads_recover_at_each_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["fiber", "wait", "failure", "termination"]);
        return;
    };
    let kind = allocation_mode(&mode);
    let timeout = Duration::from_secs(15);
    let source = "(begin (display \"out\") (display \"err\" (current-error-port)) (values 7 (string->symbol \"\") 9))";
    let mut engine = Engine::new(EngineConfig::default());
    let fiber = engine.start(source).unwrap();
    while !fiber.is_terminal() {
        fiber.run_slice(128).unwrap();
    }
    let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).unwrap();
    let ok = executor.submit(source).unwrap();
    ok.wait(timeout).unwrap();
    let failing = executor
        .submit_with(
            "42",
            10000,
            vec!["host.ss".into()],
            Some(Box::new(|_| {
                Ok(Box::new(|_| {
                    panic!("terminal error for allocation recovery")
                }))
            })),
        )
        .unwrap();
    assert!(executor.await_termination(timeout).unwrap());
    let terminal = executor.termination_failure().unwrap();
    assert_eq!(terminal.kind, ErrorKind::Fatal);
    let expected_cause = terminal.cause.unwrap();
    let read = || -> Result<Evaluation, Error> {
        match kind {
            "fiber" => fiber.result(),
            "wait" | "failure" => {
                let result = if kind == "wait" { &ok } else { &failing };
                result.wait(timeout).map_err(|err| match err {
                    AwaitError::Failure(e) => e,
                    _ => panic!("unexpected wait outcome"),
                })
            }
            "termination" => Err(executor.termination_failure().unwrap()),
            _ => unreachable!(),
        }
    };
    let check = |result: Result<Evaluation, Error>| {
        if kind == "wait" || kind == "fiber" {
            let value = result.unwrap();
            assert_eq!(value.objects.len(), 3);
            let mut printed = value.printed_values();
            assert_eq!(printed.next().unwrap().unwrap(), "7");
            assert_eq!(
                printed.next().unwrap().unwrap_err().kind,
                ErrorKind::Assertion
            );
            assert_eq!(printed.next().unwrap().unwrap(), "9");
            assert!(printed.next().is_none());
            assert_eq!(value.output, "out");
            assert_eq!(value.error_output, "err");
        } else {
            let e = result.unwrap_err();
            assert_eq!(e.kind, ErrorKind::Fatal);
            assert!(parrot_scheme_rust::ErrorCause::ptr_eq(
                e.cause.as_ref().unwrap(),
                &expected_cause
            ));
        }
    };
    check(read());
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibrated = read();
    ACTIVE.store(false, Ordering::Relaxed);
    let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(count > 0);
    check(calibrated);
    for ordinal in 1..=count {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let refused = read();
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        if matches!(kind, "wait" | "fiber") {
            assert_eq!(refused.unwrap_err().kind, ErrorKind::Resource);
        } else {
            check(refused);
        }
        check(read());
    }
    println!("{} allocations {}", kind, count);
}

#[test]
fn shared_error_cause_storage_is_fallible_and_recovers() {
    const CHILD: &str = "PARROT_SCHEME_SHARED_ERROR_CAUSE";
    const NAME: &str = "shared_error_cause_storage_is_fallible_and_recovers";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["cause"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "cause");

    let cause: std::sync::Arc<dyn std::error::Error + Send + Sync> =
        std::sync::Arc::new(std::io::Error::other("shared cause"));
    limit_injection_to_current_thread();
    THRESHOLD.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    LATER_DENIALS.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let refused = parrot_scheme_rust::ErrorCause::from_shared(cause.clone());
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(
        refused.is_none(),
        "shared cause storage must report refusal"
    );
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);

    THRESHOLD.store(0, Ordering::Relaxed);
    PERSISTENT.store(false, Ordering::Relaxed);
    let accepted = parrot_scheme_rust::ErrorCause::from_shared(cause).unwrap();
    assert_eq!(accepted.to_string(), "shared cause");
    let mut vm = Vm::default();
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn evaluation_snapshot_retries_after_each_real_allocation() {
    const CHILD: &str = "PARROT_SCHEME_EVALUATION_SNAPSHOT";
    const NAME: &str = "evaluation_snapshot_retries_after_each_real_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["snapshot"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "snapshot");
    let mut vm = Vm::default();
    let value = vm.eval("(begin (display \"out\") (display \"err\" (current-error-port)) (values (vector 42) (string->symbol \"\") 9))").unwrap();
    let check = |copy: parrot_scheme_rust::Evaluation| {
        assert_eq!(copy.values, value.values);
        assert_eq!(copy.objects, value.objects);
        assert_eq!(copy.resources, value.resources);
        assert_eq!(copy.exit_status, value.exit_status);
        assert_eq!(copy.statistics.instructions, value.statistics.instructions);
        assert_eq!(copy.output, "out");
        assert_eq!(copy.error_output, "err");
        assert_eq!(
            copy.printed_values().collect::<Vec<_>>(),
            value.printed_values().collect::<Vec<_>>()
        );
    };
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let measured = value.try_clone();
    ACTIVE.store(false, Ordering::Relaxed);
    check(measured.unwrap());
    let calls = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(calls > 0);
    for ordinal in 1..=calls {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let refused = value.try_clone();
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert_eq!(refused.unwrap_err().kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        check(value.try_clone().unwrap());
    }
    assert_eq!(vm.eval("(+ 14 28)").unwrap().values, ["42"]);
    println!("snapshot allocations {}", calls);
}

#[test]
fn wide_precision_denial_recovers_through_the_last_formatting_slice() {
    const NAME: &str = "wide_precision_denial_recovers_through_the_last_formatting_slice";
    const CHILD: &str = "PARROT_SCHEME_PRECISION_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["real", "complex"]);
        return;
    };
    let value = match allocation_mode(&mode) {
        "real" => "-0.0",
        "complex" => "1.5-2.25i",
        _ => unreachable!(),
    };
    let init = format!(
        "(define n {value}) (define width (+ (expt 2 4096) 1))
                        (define digits (number->string width)) (define saved 'original)"
    );
    let program = "(set! saved (number->string n 10 width))";
    let unchanged = "(and (eq? saved 'original) (= width (string->number digits)))";
    let expected = if value == "-0.0" {
        "(and (string=? saved (string-append \"-0.0|\" digits)) (eqv? n (string->number saved)))"
    } else {
        "(and (string=? saved (string-append \"1.5|\" digits \"-2.25|\" digits \"i\")) (eqv? n (string->number saved)))"
    };
    assert!(check_call_recovery("number->string", &init, program, unchanged, expected) > 0);
}

#[test]
fn inspection_returns_resource_errors_through_disassembly_and_finalization() {
    use parrot_scheme_rust::{Cancellation, CompilationInspector, Limits};

    const NAME: &str = "inspection_returns_resource_errors_through_disassembly_and_finalization";
    const CHILD: &str = "PARROT_SCHEME_INSPECTION_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["inspect", "disassemble"]);
        return;
    };
    limit_injection_to_current_thread();
    let bytecode = allocation_mode(&mode) == "disassemble";
    let libraries = BTreeMap::new();
    let source = "(import (rnrs)) (define (outer x) (lambda (y) (+ x y)))
                  (outer '#(17 -1/3 340282366920938463463374607431768211507/7+2i))";
    let inspect = |disassemble: bool, ordinal| {
        let token = Cancellation::default();
        let limits = Limits::default();
        let inspect = if disassemble {
            CompilationInspector::disassemble
        } else {
            CompilationInspector::inspect
        };
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = inspect("inspect.ss", source, &libraries, limits, token);
        ACTIVE.store(false, Ordering::Relaxed);
        (result, PRINT_ALLOCATION.load(Ordering::Relaxed))
    };

    // Both entry points compile the same program. Disassembly adds its output
    // after compilation, just before copying the final source digest.
    let (plain, first) = inspect(false, 0);
    let (inspected, last) = inspect(bytecode, 0);
    let plain = plain.unwrap();
    let expected = inspected.unwrap();
    assert_eq!(plain.source_sha256, expected.source_sha256);
    assert_eq!(plain.source_sha256.len(), 64);
    if bytecode {
        assert!(last > first, "disassembly must allocate its output");
    } else {
        assert_eq!(
            first, last,
            "inspection must reach the same final allocation"
        );
    }
    for ordinal in first..=last {
        let (result, _) = inspect(bytecode, ordinal);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0, "{ordinal}");
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource, "{ordinal}");
        if ordinal == last {
            assert_eq!(
                FAILED_BYTES.load(Ordering::Relaxed),
                expected.source_sha256.len()
            );
        }
        let retry = inspect(bytecode, 0).0.unwrap();
        assert_eq!(retry.bytecode(), expected.bytecode());
        assert_eq!(retry.source_sha256, expected.source_sha256);
        assert_eq!(retry.transformer_output, expected.transformer_output);
    }
    println!(
        "{mode}: recovered at {} allocation ordinals ({first}..={last})",
        last - first + 1
    );
}

#[test]
fn inspection_shares_transformer_output_after_rejected_setup_allocations() {
    use parrot_scheme_rust::{Cancellation, CompilationInspector, Limits};
    const TEST: &str = "inspection_shares_transformer_output_after_rejected_setup_allocations";
    const CHILD: &str = "PARROT_SCHEME_INSPECTION_SETUP_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["inspect", "disassemble"]);
        return;
    };
    let bytecode = allocation_mode(&mode) == "disassemble";
    let compile = if bytecode {
        CompilationInspector::disassemble
    } else {
        CompilationInspector::inspect
    };
    let source = "(import (for (rnrs) run expand))
                  (define-syntax inner (lambda (s) (display \"seen\") #'42))
                  (define-syntax outer (syntax-rules () ((_ ) (inner))))
                  (outer)";
    let libraries = BTreeMap::new();
    for (ordinal, reason) in [
        (1, "Resource ledger allocation failed"),
        (2, "Inspection collector allocation failed"),
    ] {
        let token = Cancellation::default();
        let limits = Limits::default();
        FAILED_BYTES.store(0, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let refused = compile("setup.ss", source, &libraries, limits, token);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = refused.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        check_diagnostic(&error, Some(reason));
        let retry = compile(
            "setup.ss",
            source,
            &libraries,
            Limits::default(),
            Cancellation::default(),
        )
        .unwrap();
        assert_eq!(retry.transformer_output, "seen");
        assert_eq!(retry.steps().len(), 2);
        assert_eq!(!retry.bytecode().is_empty(), bytecode);
    }
}

#[test]
fn wide_power_of_two_radix_output_recovers_from_allocation_failure() {
    const TEST: &str = "wide_power_of_two_radix_output_recovers_from_allocation_failure";
    const CHILD: &str = "PARROT_SCHEME_RADIX_OUTPUT_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["2", "8", "16"]);
        return;
    };
    let radix = allocation_mode(&mode);
    let magnitude = format!("1{}b", "0".repeat(1111));
    let denominator = format!("2{}d", "0".repeat(1030));
    let init = format!("(define input #x-{magnitude}/7+5/{denominator}i) (define result 'old)");
    check_call_recovery(
        "number->string",
        &init,
        &format!("(set! result (number->string input {radix}))"),
        "(eq? result 'old)",
        &format!("(= input (string->number result {radix}))"),
    );
}

#[test]
fn record_descriptors_recover_when_reading_metadata_or_building_a_constructor() {
    const TEST: &str = "record_descriptors_recover_when_reading_metadata_or_building_a_constructor";
    const CHILD: &str = "PARROT_SCHEME_RECORD_METADATA_DENIAL";
    let operations = [
        "record-type-name",
        "record-type-uid",
        "record-type-field-names",
        "record-type-parent",
        "record-type-generative?",
        "record-type-sealed?",
        "record-type-opaque?",
        "record-field-mutable?",
        "make-record-constructor-descriptor",
    ];
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &operations);
        return;
    };
    let op = allocation_mode(&mode);
    let init = "(define parent (make-record-type-descriptor 'parent #f #f #f #f '#((mutable a))))
        (define rtd (make-record-type-descriptor 'child-name parent 'child-uid #f #t '#((immutable b) (mutable c))))
        (define out 'old)";
    let (arguments, check) = match op {
        "record-type-name" => ("rtd", "(eq? out 'child-name)"),
        "record-type-uid" => ("rtd", "(eq? out 'child-uid)"),
        "record-type-field-names" => ("rtd", "(equal? out '#(b c))"),
        "record-type-parent" => ("rtd", "(eq? out parent)"),
        "record-type-generative?" | "record-type-sealed?" => ("rtd", "(eq? out #f)"),
        "record-type-opaque?" => ("rtd", "(eq? out #t)"),
        "record-field-mutable?" => ("rtd 1", "(eq? out #t)"),
        "make-record-constructor-descriptor" => {
            ("rtd #f #f", "(procedure? (record-constructor out))")
        }
        _ => unreachable!(),
    };
    check_call_recovery(
        op,
        init,
        &format!("(set! out ({op} {arguments}))"),
        "(eq? out 'old)",
        check,
    );
}

#[test]
fn record_fields_and_compound_conditions_recover_at_call_allocations() {
    const TEST: &str = "record_fields_and_compound_conditions_recover_at_call_allocations";
    const CHILD: &str = "PARROT_SCHEME_RECORD_FIELDS_DENIAL";
    let modes = [
        "accessor",
        "mutator",
        "predicate",
        "condition",
        "simple-conditions",
        "message-condition?",
        "make-message-condition",
    ];
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &modes);
        return;
    };
    let init = "(define-record-type (entry create entry?) (fields (mutable slot read-slot write-slot!) (immutable pad)))
        (define e (create 'original 2)) (define msg (make-message-condition \"error\"))
        (define comp (condition (make-warning) msg)) (define pred (condition-predicate (record-type-descriptor &message)))
        (define result 'old)";
    let (op, expr, check) = match allocation_mode(&mode) {
        "accessor" => ("#<procedure>", "(read-slot e)", "(eq? result 'original)"),
        "mutator" => (
            "#<procedure>",
            "(write-slot! e 'new)",
            "(eq? (read-slot e) 'new)",
        ),
        "predicate" => ("#<procedure>", "(pred comp)", "(eq? result #t)"),
        "condition" => (
            "condition",
            "(condition comp msg)",
            "(= (length (simple-conditions result)) 3)",
        ),
        "simple-conditions" => (
            "simple-conditions",
            "(simple-conditions comp)",
            "(eq? (cadr result) msg)",
        ),
        "message-condition?" => (
            "message-condition?",
            "(message-condition? comp)",
            "(eq? result #t)",
        ),
        "make-message-condition" => (
            "make-message-condition",
            "(make-message-condition \"again\")",
            "(equal? (condition-message result) \"again\")",
        ),
        _ => unreachable!(),
    };
    check_call_recovery(
        op,
        init,
        &format!("(set! result {expr})"),
        "(and (eq? result 'old) (eq? (read-slot e) 'original))",
        check,
    );
}

#[test]
fn rejected_record_type_creation_leaves_a_fresh_uid_available() {
    const TEST: &str = "rejected_record_type_creation_leaves_a_fresh_uid_available";
    const CHILD: &str = "PARROT_SCHEME_RECORD_TYPE_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["fresh", "existing", "anonymous"]);
        return;
    };
    let op = "make-record-type-descriptor";
    let setup = "(define out 'old) (define fields '#((mutable x) (immutable y)))";
    let (init, uid, unchanged, check) = match allocation_mode(&mode) {
        "fresh" => (
            setup.to_owned(),
            "'fresh",
            // Compatible declarations resolve to the first descriptor. A different name
            // tells us whether the rejected call published its UID.
            "(and (eq? out 'old) (eq? 'alternate (record-type-name (make-record-type-descriptor 'alternate #f 'fresh #f #f fields))))",
            "(eq? out (make-record-type-descriptor 'candidate #f 'fresh #f #f fields))",
        ),
        "existing" => (
            format!(
                "{setup} (define prior (make-record-type-descriptor 'candidate #f 'used #f #f fields))"
            ),
            "'used",
            "(eq? out 'old)",
            "(eq? out prior)",
        ),
        "anonymous" => (
            setup.to_owned(),
            "#f",
            "(eq? out 'old)",
            "(record-type-generative? out)",
        ),
        _ => unreachable!(),
    };
    check_call_recovery(
        op,
        &init,
        &format!("(set! out ({op} 'candidate #f {uid} #f #f fields))"),
        unchanged,
        check,
    );
}

#[test]
fn continuations_recover_after_refused_capture_and_restore() {
    const TEST: &str = "continuations_recover_after_refused_capture_and_restore";
    const CHILD: &str = "PARROT_SCHEME_CONTINUATION_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            TEST,
            CHILD,
            &[
                "capture",
                "wind-capture",
                "restore",
                "wind-restore",
                "transfer-capture",
            ],
        );
        return;
    };
    let init = "(define value 0) (define keep #f) (define (noop) #t)";
    let (op, setup, call, unchanged, check) = match allocation_mode(&mode) {
        "capture" => (
            "call-with-current-continuation",
            init.to_owned(),
            "(set! value (+ 3 (call/cc (lambda (k) 9))))",
            "(zero? value)",
            "(= value 12)",
        ),
        "wind-capture" => (
            "call-with-current-continuation",
            init.to_owned(),
            "(set! value (with-exception-handler noop (lambda () (dynamic-wind noop (lambda () (+ 3 (call/cc (lambda (k) 9)))) noop))))",
            "(zero? value)",
            "(= value 12)",
        ),
        "restore" => (
            "#<procedure>",
            format!("{init} (set! value (+ 3 (call/cc (lambda (k) (set! keep k) 2))))"),
            "(keep 9)",
            "(= value 5)",
            "(= value 12)",
        ),
        "wind-restore" => (
            "#<procedure>",
            format!(
                "{init} (set! value (with-exception-handler noop (lambda () (dynamic-wind noop (lambda () (+ 3 (call/cc (lambda (k) (set! keep k) 2)))) noop))))"
            ),
            "(keep 9)",
            "(= value 5)",
            "(= value 12)",
        ),
        "transfer-capture" => (
            "call-with-current-continuation",
            format!(
                "{init} (define jumping #f)
                (set! value (dynamic-wind
                    (lambda () (if jumping (call/cc (lambda (k) #t)) #f))
                    (lambda () (+ 3 (call/cc (lambda (k) (set! keep k) 2))))
                    noop))"
            ),
            "(begin (set! jumping #t) (keep 9))",
            "(= value 5)",
            "(= value 12)",
        ),
        _ => unreachable!(),
    };
    check_call_recovery(op, &setup, call, unchanged, check);
}

#[test]
fn raised_failures_recover_at_each_call_allocation() {
    const NAME: &str = "raised_failures_recover_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_FAILURE_CONDITION_ALLOCATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["error", "assertion-violation"]);
        return;
    };
    limit_injection_to_current_thread();
    let op = allocation_mode(&mode);
    let init = "(define msg (string-copy \"Aλ😀\")) (define arg (vector 1 2))
                (define saved 'original)";
    let (who, detail) = if op == "error" {
        (
            "'producer",
            "(and (error? saved) (eq? (condition-who saved) 'producer))",
        )
    } else {
        (
            "#f",
            "(and (assertion-violation? saved) (not (who-condition? saved)))",
        )
    };
    let program =
        format!("(set! saved (guard (e (else e)) ({op} {who} msg arg 'last) 'unexpected))");
    let unchanged = "(and (eq? saved 'original) (string=? msg \"Aλ😀\") (= (vector-ref arg 0) 1))";
    let expected = format!(
        "(and {detail} (equal? (condition-irritants saved) (list arg 'last))
              (eq? (car (condition-irritants saved)) arg)
              (begin (string-set! msg 0 #\\Z) (string=? (condition-message saved) \"Aλ😀\")))"
    );
    check_call_recovery(op, init, &program, unchanged, &expected);
}

#[test]
fn resumed_failure_conditions_recover_at_each_call_allocation() {
    const NAME: &str = "resumed_failure_conditions_recover_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_SLICED_FAILURE_ALLOCATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["error", "assertion-violation"]);
        return;
    };
    limit_injection_to_current_thread();
    let op = allocation_mode(&mode);
    let init = "(define msg (make-string 513 #\\x3bb)) (define arg (vector 1)) (define saved 'old)";
    let program = format!("(set! saved (guard (c (else c)) ({op} #f msg arg 7)))");
    let check = format!("(and ({op}? saved) (= (string-length (condition-message saved)) 513)
        (eq? arg (car (condition-irritants saved))) (equal? (cdr (condition-irritants saved)) '(7)))");
    check_call_recovery(op, init, &program, "(eq? saved 'old)", &check);
}

#[test]
fn uncaught_utf8_and_snapshot_buffers_recover_from_allocator_denial() {
    use parrot_scheme_rust::RunState;
    const CHILD: &str = "PARROT_SCHEME_HOST_MESSAGE_OOM";
    const NAME: &str = "uncaught_utf8_and_snapshot_buffers_recover_from_allocator_denial";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["utf8", "snapshot"]);
        return;
    };
    limit_injection_to_current_thread();
    let target = allocation_mode(&mode);
    let mut vm = Vm::default();
    vm.eval("(define t (make-string 1025 #\\x1f642)) (define ex (condition (make-message-condition t)))").unwrap();
    let program = "(raise ex)";
    vm.start_named("denial.ss", program).unwrap();
    let bytes = 1025 * 4;
    if target == "utf8" {
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
    } else {
        // 诊断缓冲区还容纳错误码和源位置，先让完整正文的精确预留通过。
        THRESHOLD.store(bytes + 1, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let error = loop {
        match vm.run_slice(1) {
            Err(error) => break error,
            Ok(RunState::Yielded) => (),
            _ => panic!("expected uncaught condition"),
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let denied = FAILED_BYTES.load(Ordering::Relaxed);
    if target == "utf8" {
        assert_eq!(denied, bytes);
        assert_eq!(error.kind, ErrorKind::Resource);
    } else {
        assert!(denied > bytes && denied < bytes + 256);
        if PERSISTENT.load(Ordering::Relaxed) {
            // 后续保活异常对象也可能被分配器拒绝。
            assert!(matches!(
                error.kind,
                ErrorKind::Resource | ErrorKind::Uncaught
            ));
        } else {
            assert_eq!(error.kind, ErrorKind::Uncaught);
            assert_eq!(error.message, "🙂".repeat(1025));
            assert!(error.condition.is_some());
            assert_eq!(error.span.as_ref().unwrap().name.as_ref(), "denial.ss");
        }
    }
    vm.try_collect_garbage().unwrap();
    let retry = vm.eval(program).unwrap_err();
    assert_eq!(retry.kind, ErrorKind::Uncaught);
    assert_eq!(retry.message, "🙂".repeat(1025));
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn native_table_registration_survives_each_denied_allocation() {
    const NAME: &str = "native_table_registration_survives_each_denied_allocation";
    const CHILD: &str = "PARROT_SCHEME_NATIVE_TABLE_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["empty", "unique", "shared"]);
        return;
    };
    limit_injection_to_current_thread();
    let shape = allocation_mode(&mode);
    let function = |value| {
        NativeFunction::new(0, 0, move |context, _| Ok(vec![context.integer(value)?])).unwrap()
    };
    let first = NativeLibrary::new(
        "sample first",
        vec![1],
        BTreeMap::from([("old".into(), function(40))]),
    )
    .unwrap();
    let next = NativeLibrary::new(
        "sample next",
        vec![1],
        (0..83).map(|n| (format!("step{n}"), function(n))).collect(),
    )
    .unwrap();
    let make_vm = || {
        let mut vm = Vm::default();
        if shape != "empty" {
            vm.add_native_library(first.clone()).unwrap();
        }
        if shape == "shared" {
            let form = "(import (rnrs) (for (sample first) expand)) (define-syntax get-old (lambda (s) (datum->syntax #'get-old (old)))) (get-old)";
            assert_eq!(vm.eval(form).unwrap().values, ["40"]);
        }
        vm
    };
    let register = |vm: &mut Vm, ordinal| {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.add_native_library(next.clone());
        ACTIVE.store(false, Ordering::Relaxed);
        result
    };
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    let mut reference = make_vm();
    register(&mut reference, 0).unwrap();
    let calls = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(calls > 0);
    for ordinal in 1..=calls {
        let mut vm = make_vm();
        assert_eq!(
            register(&mut vm, ordinal).unwrap_err().kind,
            ErrorKind::Resource
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        vm.try_collect_garbage().unwrap();
        if shape != "empty" {
            assert_eq!(
                vm.eval("(import (sample first)) (old)").unwrap().values,
                ["40"]
            );
        }
        vm.add_native_library(next.clone()).unwrap();
        let program = "(import (rnrs) (sample next) (for (sample next) expand)) (define-syntax two (lambda (s) (datum->syntax #'two (step2)))) (+ (step40) (two))";
        assert_eq!(vm.eval(program).unwrap().values, ["42"]);
    }
    println!("registered {shape}: {calls} allocation sites");
}

#[test]
fn record_errors_survive_diagnostic_allocation_failure() {
    const NAME: &str = "record_errors_survive_diagnostic_allocation_failure";
    const CHILD: &str = "PARROT_SCHEME_RECORD_LIMIT_DIAGNOSTIC";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["uid", "depth", "arity"]);
        return;
    };
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval(
        "(import (rnrs)) (define saved 41)
             (define (descriptor parent uid)
               (make-record-type-descriptor 'event parent uid #f #f '#()))",
    )
    .unwrap();
    let (call, message, kind) = match allocation_mode(&mode) {
        "uid" => {
            vm.eval(
                "(do ((i 0 (+ i 1))) ((= i 4096))
                        (descriptor #f (string->symbol (number->string i))))",
            )
            .unwrap();
            (
                "(descriptor #f 'extra)",
                "Record UID registry limit exceeded",
                ErrorKind::Restriction,
            )
        }
        "depth" => {
            vm.eval(
                "(define deepest (do ((i 0 (+ i 1)) (p #f (descriptor p #f)))
                                        ((= i 128) p)))",
            )
            .unwrap();
            (
                "(descriptor deepest #f)",
                "Record descriptor limit exceeded",
                ErrorKind::Restriction,
            )
        }
        "arity" => {
            vm.eval("(define is-event? (record-predicate (descriptor #f #f)))")
                .unwrap();
            (
                "(is-event?)",
                "Record procedure arity mismatch",
                ErrorKind::Arity,
            )
        }
        _ => unreachable!(),
    };
    vm.start(call).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(message.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        let result = vm.run_slice(32);
        if !matches!(result, Ok(parrot_scheme_rust::RunState::Yielded)) {
            break result;
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), message.len());
    assert_eq!(error.kind, kind);
    assert!(error.message.is_empty());
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
    assert_eq!(vm.eval(call).unwrap_err().message, message);
    assert_eq!(
        vm.eval("(record-type-generative? (descriptor #f #f))")
            .unwrap()
            .values,
        ["#t"]
    );
}

mod file_reads {
    use super::*;
    use parrot_scheme_rust::{
        FileError, FileErrorKind, FileHandle, FileOptions, FileResult, FileSystem,
    };
    use std::sync::Arc;

    struct Device;
    struct Reader(String, bool);

    impl FileSystem for Device {
        fn open(&self, name: &str, _: FileOptions) -> FileResult<Box<dyn FileHandle>> {
            Ok(Box::new(Reader(name.to_owned(), false)))
        }
        fn delete(&self, _: &str) -> FileResult<()> {
            unreachable!()
        }
        fn exists(&self, _: &str) -> FileResult<bool> {
            Ok(true)
        }
    }

    impl FileHandle for Reader {
        fn read(&mut self, buffer: &mut [u8]) -> FileResult<usize> {
            if self.1 {
                return Ok(0);
            }
            self.1 = true;
            buffer.fill(65);
            match self.0.as_str() {
                "error" => Err(FileError {
                    kind: FileErrorKind::Read,
                    message: "read failed".into(),
                }),
                "oversized" => Ok(buffer.len() + 1),
                "empty" => Ok(0),
                "partial" => Ok(buffer.len().min(2)),
                _ => Ok(buffer.len()),
            }
        }
        fn write(&mut self, _: &[u8]) -> FileResult<usize> {
            unreachable!()
        }
        fn position(&mut self) -> FileResult<u64> {
            Ok(0)
        }
        fn seek(&mut self, _: u64) -> FileResult<()> {
            Ok(())
        }
    }

    fn session() -> Vm {
        let mut vm = Vm::default();
        vm.set_filesystem(Some(Arc::new(Device))).unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define buf (make-bytevector 8200 90))").unwrap();
        vm
    }

    #[test]
    fn callback_commits_only_the_reported_prefix() {
        for (mode, expected) in [
            ("error", "(read 90 90 90 90 90 90)"),
            ("oversized", "(assertion 90 90 90 90 90 90)"),
            ("empty", "(0 90 90 90 90 90 90)"),
            ("partial", "(2 90 65 65 90 90 90)"),
            ("full", "(4 90 65 65 65 65 90)"),
        ] {
            let mut vm = session();
            let program = format!(
                r#"(let* ((p (open-file-input-port "{mode}"))
                (n (guard (c ((i/o-read-error? c) 'read)
                             ((assertion-violation? c) 'assertion))
                    (get-bytevector-n! p buf 1 4))))
                (close-port p)
                (cons (if (eof-object? n) 0 n) (map (lambda (i) (bytevector-u8-ref buf i)) '(0 1 2 3 4 5))))"#
            );
            assert_eq!(vm.eval(&program).unwrap().values, [expected], "{mode}");
        }
    }

    #[test]
    fn denied_read_window_preserves_bytes_and_vm_recovers() {
        const NAME: &str = "file_reads::denied_read_window_preserves_bytes_and_vm_recovers";
        const CHILD: &str = "PARROT_SCHEME_FILE_READ_WINDOW";
        let Ok(mode) = std::env::var(CHILD) else {
            run_allocation_children(NAME, CHILD, &["read"]);
            return;
        };
        assert_eq!(allocation_mode(&mode), "read");
        let mut vm = session();
        let program = r#"(let ((p (open-file-input-port "full")))
            (let ((n (get-bytevector-n! p buf 2 991))) (close-port p) n))"#;
        vm.start(program).unwrap();
        limit_injection_to_current_thread();
        // The Scheme port first creates a bytevector, then the driver stages the read.
        SKIP_EXACT_MATCHES.store(1, Ordering::Relaxed);
        EXACT_BYTES.store(991, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let failure = loop {
            match vm.run_slice(1) {
                Err(error) => break error,
                Ok(parrot_scheme_rust::RunState::Yielded) => (),
                Ok(_) => panic!("expected allocation denial"),
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 991);
        assert_eq!(failure.kind, ErrorKind::Resource);
        check_diagnostic(&failure, Some("File read buffer allocation failed"));
        let inspect = "(map (lambda (i) (bytevector-u8-ref buf i)) '(1 2 992 993))";
        assert_eq!(vm.eval(inspect).unwrap().values, ["(90 90 90 90)"]);
        assert_eq!(vm.eval(program).unwrap().values, ["991"]);
        assert_eq!(vm.eval(inspect).unwrap().values, ["(90 65 65 90)"]);
    }
}

#[test]
fn file_lookup_recovers_after_filename_or_condition_allocation_denial() {
    use parrot_scheme_rust::{
        FileError, FileErrorKind, FileHandle, FileOptions, FileResult, FileSystem,
    };
    use std::sync::{Arc, Mutex};

    struct Lookup {
        calls: AtomicUsize,
        message: Mutex<Option<String>>,
        expected: String,
    }
    impl FileSystem for Lookup {
        fn open(&self, _: &str, _: FileOptions) -> FileResult<Box<dyn FileHandle>> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> FileResult<()> {
            unreachable!()
        }
        fn exists(&self, name: &str) -> FileResult<bool> {
            assert_eq!(name, self.expected);
            self.calls.fetch_add(1, Ordering::Relaxed);
            match self.message.lock().unwrap().take() {
                Some(message) => Err(FileError {
                    kind: FileErrorKind::Protection,
                    message,
                }),
                None => Ok(true),
            }
        }
    }

    const NAME: &str = "file_lookup_recovers_after_filename_or_condition_allocation_denial";
    const CHILD: &str = "PARROT_SCHEME_FILE_LOOKUP_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["filename", "condition"]);
        return;
    };
    let condition = allocation_mode(&mode) == "condition";
    let driver = Arc::new(Lookup {
        expected: "猫".repeat(601),
        message: Mutex::new(condition.then(|| "雪".repeat(613))),
        calls: AtomicUsize::new(0),
    });
    let mut vm = Vm::default();
    vm.set_filesystem(Some(driver.clone())).unwrap();
    vm.enable_interaction().unwrap();
    vm.eval("(define name (make-string 601 #\\猫)) (define saved 'before)")
        .unwrap();
    let lookup = "(set! saved (guard (c ((i/o-file-protection-error? c)
        (list (string=? name (i/o-error-filename c))
              (string=? (make-string 613 #\\雪) (condition-message c)))))
        (file-exists? name)))";
    vm.start(lookup).unwrap();
    let size = if condition {
        613 * size_of::<char>()
    } else {
        driver.expected.len()
    };
    EXACT_BYTES.store(size, Ordering::Relaxed);
    limit_injection_to_current_thread();
    ACTIVE.store(true, Ordering::Relaxed);
    let err = loop {
        match vm.run_slice(1) {
            Err(err) => break err,
            Ok(parrot_scheme_rust::RunState::Yielded) => (),
            Ok(_) => panic!("expected allocation denial"),
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(err.kind, ErrorKind::Resource);
    check_diagnostic(
        &err,
        Some(if condition {
            "File condition message allocation failed"
        } else {
            "Filename allocation failed"
        }),
    );
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    assert_eq!(driver.calls.load(Ordering::Relaxed), usize::from(condition));
    assert_eq!(vm.eval("saved").unwrap().values, ["before"]);
    if condition {
        *driver.message.lock().unwrap() = Some("雪".repeat(613));
    }
    vm.eval(lookup).unwrap();
    assert_eq!(
        vm.eval("saved").unwrap().values,
        [if condition { "(#t #t)" } else { "#t" }]
    );
}

#[test]
fn hashtable_enumeration_recovers_after_column_allocation_fails() {
    const NAME: &str = "hashtable_enumeration_recovers_after_column_allocation_fails";
    const CHILD: &str = "PARROT_SCHEME_TABLE_COLUMN_OOM";
    const WIDTH: usize = 37;
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["keys", "entries-keys", "entries-values", "entries-pair"],
        );
        return;
    };
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.eval(&format!(
        "(define t (make-eqv-hashtable)) (define saved 'old)
        (do ((n 0 (+ n 1))) ((= n {WIDTH})) (hashtable-set! t n (+ n 100)))"
    ))
    .unwrap();

    // 用等长 Scheme 向量的实际申请量定位列缓冲区，兼容不同目标的 Value 布局。
    vm.start(&format!("(make-vector {WIDTH})")).unwrap();
    PAYLOAD_MULTIPLE.store(WIDTH, Ordering::Relaxed);
    THRESHOLD.store(WIDTH * size_of::<usize>(), Ordering::Relaxed);
    let run_to_denial = |vm: &mut Vm| {
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = loop {
            match vm.run_slice(1) {
                Ok(parrot_scheme_rust::RunState::Yielded) => (),
                other => break other,
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.expect_err("expected an allocation failure")
    };
    let error = run_to_denial(&mut vm);
    assert_eq!(error.message, "Container buffer allocation failed");
    let bytes = FAILED_BYTES.swap(0, Ordering::Relaxed);
    let case = allocation_mode(&mode);
    let enumerate = if case == "keys" {
        "(set! saved (list (hashtable-keys t)))"
    } else {
        "(set! saved (call-with-values (lambda () (hashtable-entries t)) list))"
    };
    vm.start(enumerate).unwrap();
    THRESHOLD.store(0, Ordering::Relaxed);
    PAYLOAD_MULTIPLE.store(0, Ordering::Relaxed);
    let (denied_size, diagnostic) = if case == "entries-pair" {
        // 两列均已取得存储后，拒绝包含两个向量的返回容器。
        PRELUDE_BYTES.store(bytes, Ordering::Relaxed);
        PRELUDE_REMAINING.store(2, Ordering::Relaxed);
        (2 * (bytes / WIDTH), "Return values allocation failed")
    } else {
        (bytes, "Hashtable enumeration buffer allocation failed")
    };
    EXACT_BYTES.store(denied_size, Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(usize::from(case == "entries-values"), Ordering::Relaxed);
    let error = run_to_denial(&mut vm);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), denied_size);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some(diagnostic));
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(list saved (hashtable-size t) (hashtable-ref t 7 #f))")
            .unwrap()
            .values,
        ["(old 37 107)"]
    );
    vm.eval(enumerate).unwrap();
    assert_eq!(
        vm.eval("(vector-length (car saved))").unwrap().values,
        ["37"]
    );
    if case != "keys" {
        assert_eq!(
            vm.eval("(equal? (vector-map (lambda (k) (+ 100 k)) (car saved)) (cadr saved))")
                .unwrap()
                .values,
            ["#t"]
        );
    }
    vm.eval("(vector-set! (car saved) 0 'changed)").unwrap();
    assert_eq!(
        vm.eval("(hashtable-contains? t 'changed)").unwrap().values,
        ["#f"]
    );
}

use parrot_scheme_rust::Debugger;

#[test]
fn failed_breakpoint_registration_preserves_entries_and_next_id() {
    const NAME: &str = "failed_breakpoint_registration_preserves_entries_and_next_id";
    const CHILD: &str = "PARROT_SCHEME_BREAKPOINT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["line-name", "line-list", "proc-name", "proc-list"],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    let line = kind.starts_with("line");
    let name = "breakpointλ".repeat(41);
    let register = |d: &mut Debugger| {
        if line {
            d.break_at(&name, 19)
        } else {
            d.break_procedure(&name)
        }
    };
    let mut debugger = Debugger::default();
    assert_eq!(debugger.break_at("existing.ss", 7).unwrap(), 1);
    let mut entries = 1;
    if kind.ends_with("list") {
        // 从空表开始，第一次申请名称，第二次申请断点表，无需假定 Vec 的初始容量。
        debugger = Debugger::default();
        entries = 0;
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(2, Ordering::Relaxed);
    } else {
        EXACT_BYTES.store(name.len(), Ordering::Relaxed);
    }
    limit_injection_to_current_thread();
    ACTIVE.store(true, Ordering::Relaxed);
    let result = register(&mut debugger);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.expect_err("registration must report allocation failure");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    assert_eq!(debugger.breakpoints().len(), entries);
    if entries > 0 {
        let first = &debugger.breakpoints()[0];
        assert_eq!(
            (first.id, first.source.as_deref(), first.line),
            (1, Some("existing.ss"), 7)
        );
    }
    assert_eq!(register(&mut debugger).unwrap(), entries as u64 + 1);
    let breakpoint = debugger.breakpoints().last().unwrap();
    if line {
        assert_eq!(breakpoint.source.as_deref(), Some(name.as_str()));
        assert_eq!(breakpoint.line, 19);
    } else {
        assert_eq!(breakpoint.procedure.as_deref(), Some(name.as_str()));
    }
}

#[test]
fn syntax_cycle_table_failure_preserves_the_binding_and_vm() {
    use parrot_scheme_rust::RunState;
    const NAME: &str = "syntax_cycle_table_failure_preserves_the_binding_and_vm";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_CYCLE_TABLE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["generate-temporaries", "syntax->datum", "datum->syntax"],
        );
        return;
    };
    let operation = allocation_mode(&mode);
    limit_injection_to_current_thread();
    let (call, length) = match operation {
        "generate-temporaries" => ("(generate-temporaries source)", "(length saved)"),
        "syntax->datum" => ("(syntax->datum source)", "(length saved)"),
        "datum->syntax" => (
            "(datum->syntax #'here source)",
            "(length (syntax->datum saved))",
        ),
        _ => unreachable!(),
    };
    let event = format!("CALL {operation}");
    let program = format!("(set! saved {call})");
    for capacity in [1, 4, 8, 24] {
        let table = hashbrown::HashTable::<usize>::with_capacity(capacity);
        let bytes = table.allocation_size();
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval(&format!(
            "(define source '({})) (define saved 'old)",
            "1 ".repeat(24)
        ))
        .unwrap();
        vm.start(&program).unwrap();
        for _ in 0..100 {
            if vm.debug_event().operation == event {
                break;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        EXACT_BYTES.store(bytes, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
        let error = loop {
            assert_eq!(vm.debug_event().operation, event);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = vm.run_slice(1);
            ACTIVE.store(false, Ordering::Relaxed);
            match result {
                Err(error) => break error,
                Ok(RunState::Yielded) => (),
                _ => panic!("cycle table allocation was expected"),
            }
        };
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
        assert_eq!(error.kind, ErrorKind::Resource);
        check_diagnostic(&error, Some("Syntax cycle table allocation failed"));
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(eq? saved 'old)").unwrap().values, ["#t"]);
        vm.eval(&program).unwrap();
        assert_eq!(vm.eval(length).unwrap().values, ["24"]);
    }
}

#[test]
fn generated_identifiers_recover_at_every_call_allocation() {
    const NAME: &str = "generated_identifiers_recover_at_every_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_TEMPORARY_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["pairs", "syntax"]);
        return;
    };
    let init = match allocation_mode(&mode) {
        "pairs" => "(define input '(x y)) (define saved 'old)",
        "syntax" => "(define input #'(x y)) (define saved 'old)",
        _ => unreachable!(),
    };
    check_call_recovery(
        "generate-temporaries",
        init,
        "(set! saved (generate-temporaries input))",
        "(eq? saved 'old)",
        "(and (= (length saved) 2)
              (for-all identifier? saved)
              (not (bound-identifier=? (car saved) (cadr saved)))
              (equal? (map syntax->datum saved) '(temporary-1 temporary-2)))",
    );
}

#[test]
fn transcoded_bytes_recover_when_the_decoder_buffer_cannot_grow() {
    use parrot_scheme_rust::RunState;
    const NAME: &str = "transcoded_bytes_recover_when_the_decoder_buffer_cannot_grow";
    const CHILD: &str = "PARROT_SCHEME_TRANSCODED_BYTE_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["append"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "append");
    let mut vm = Vm::default();
    vm.eval(
        r#"(import (rnrs))
        (define stage 0)
        (define (fresh)
          (set! stage 0)
          (transcoded-port
            (make-custom-binary-input-port "octets"
              (lambda (buffer start count)
                (if (= stage 0)
                    (begin (set! stage 1) (bytevector-u8-set! buffer start 65) 1)
                    (begin (set! stage 2) 0)))
              #f #f #f)
            (native-transcoder)))
        (define saved 'old)"#,
    )
    .unwrap();
    vm.start("(set! saved (get-char (fresh)))").unwrap();
    limit_injection_to_current_thread();
    // 修复前的实现只有 %transcoded-byte，修复后在消费底层字节前多一次预留。
    // 修复后的实现在消费底层字节前先预留，故障应落在该次预留上。
    let decode_step = |operation: &str| operation == "CALL %transcoded-need";
    for _ in 0..4096 {
        if decode_step(&vm.debug_event().operation) {
            break;
        }
        assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
    }
    assert!(decode_step(&vm.debug_event().operation));
    // 解码缓冲区由空向量首字节扩容，恰好申请一个 u32。
    EXACT_BYTES.store(size_of::<u32>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let error = loop {
        match vm.run_slice(1) {
            Err(error) => break error,
            Ok(RunState::Yielded) => (),
            Ok(_) => panic!("decoder buffer growth was expected"),
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size_of::<u32>());
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Decoded port buffer allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(eq? saved 'old)").unwrap().values, ["#t"]);
    vm.eval("(set! saved (get-char (fresh)))").unwrap();
    assert_eq!(vm.eval(r"(char=? saved #\A)").unwrap().values, ["#t"]);
}

#[test]
fn debugger_entry_pause_needs_no_heap_allocation() {
    const CHILD: &str = "PARROT_SCHEME_DEBUG_ENTRY";
    const NAME: &str = "debugger_entry_pause_needs_no_heap_allocation";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["pause"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "pause");
    limit_injection_to_current_thread();
    let mut debugger = Debugger::default();
    ACTIVE.store(true, Ordering::Relaxed);
    debugger.pause();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert!(debugger.paused());
    assert_eq!(debugger.reason(), "entry");
}

#[cfg(feature = "std")]
#[test]
fn debugger_history_and_stop_failures_allow_a_new_submission() {
    use parrot_scheme_rust::{DebugEvent, DebugTrace, Engine};
    const CHILD: &str = "PARROT_SCHEME_DEBUG_STORAGE";
    const NAME: &str = "debugger_history_and_stop_failures_allow_a_new_submission";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["history", "breakpoint"]);
        return;
    };
    let kind = allocation_mode(&mode);
    limit_injection_to_current_thread();
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    session.evaluate("setup.ss", "(define saved 41)").unwrap();
    let size = if kind == "history" {
        session
            .with_debugger(|d| d.trace(DebugTrace::Instructions))
            .unwrap();
        let mut sample = std::collections::VecDeque::<DebugEvent>::new();
        sample.try_reserve(1).unwrap();
        sample.capacity() * size_of::<DebugEvent>()
    } else {
        session
            .with_debugger(|d| d.break_at("call.ss", 1))
            .unwrap()
            .unwrap();
        "breakpoint ".len() + u64::MAX.ilog10() as usize + 1
    };
    session.start("call.ss", "(set! saved 99)").unwrap();
    EXACT_BYTES.store(size, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = session.pump(64);
    ACTIVE.store(false, Ordering::Relaxed);
    let failure = result.expect_err("debug storage should report resource exhaustion");
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    assert_eq!(failure.kind, ErrorKind::Resource);
    let message = if kind == "history" {
        "Debug history allocation failed"
    } else {
        "Breakpoint reason allocation failed"
    };
    check_diagnostic(&failure, Some(message));
    session
        .with_debugger(|d| {
            assert!(d.history().is_empty());
            assert!(!d.paused());
            assert!(d.reason().is_empty());
            d.clear_breakpoints();
        })
        .unwrap();
    assert_eq!(
        session.evaluate("retry.ss", "(+ saved 1)").unwrap().values,
        ["42"]
    );
}

#[cfg(feature = "std")]
#[test]
fn procedure_breakpoint_lookup_leaves_unrelated_global_names_borrowed() {
    use parrot_scheme_rust::{DebugMode, Engine};
    const CHILD: &str = "PARROT_SCHEME_DEBUG_ALIAS_BORROW";
    const NAME: &str = "procedure_breakpoint_lookup_leaves_unrelated_global_names_borrowed";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["alias"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "alias");
    limit_injection_to_current_thread();
    let mut engine = Engine::default();
    let session = engine.interaction().unwrap();
    let unrelated = "a".repeat(2033);
    session
        .evaluate(
            "setup.ss",
            &format!("(define {unrelated} 0) (define (target x) x) (define z target)"),
        )
        .unwrap();
    session
        .with_debugger(|d| d.break_procedure("z"))
        .unwrap()
        .unwrap();
    session.start("call.ss", "(target 42)").unwrap();
    EXACT_BYTES.store(unrelated.len(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    while !session.paused().unwrap() && !session.is_terminal().unwrap() {
        session.pump(1).unwrap();
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert!(session.paused().unwrap());
    session.with_debugger(|d| d.clear_breakpoints()).unwrap();
    session.resume(DebugMode::Continue).unwrap();
    while !session.is_terminal().unwrap() {
        session.pump(64).unwrap();
    }
    assert_eq!(session.result().unwrap().values, ["42"]);
}

#[test]
fn macro_trace_allocation_errors_preserve_the_error_and_allow_retry() {
    use parrot_scheme_rust::expansion_trace;
    use triomphe::Arc;

    const NAME: &str = "macro_trace_allocation_errors_preserve_the_error_and_allow_retry";
    const CHILD: &str = "PARROT_SCHEME_EXPANSION_TRACE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["trace"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "trace");
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define saved 41)").unwrap();
    let mut program = String::from("(define-syntax m0 (syntax-rules () ((_) (car 1))))\n");
    for number in 1..32 {
        program.push_str(&format!(
            "(define-syntax m{number} (syntax-rules () ((_) (m{}))))\n",
            number - 1
        ));
    }
    program.push_str("(m31)");
    vm.start_named("history.ss", &program).unwrap();
    let failure = loop {
        match vm.run_slice(64) {
            Err(failure) => break failure,
            Ok(parrot_scheme_rust::RunState::Yielded) => {}
            Ok(_) => panic!("expected macro use to fail"),
        }
    };
    let span = failure.span.as_deref().expect("macro application location");
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let reference = expansion_trace(span, 64);
    ACTIVE.store(false, Ordering::Relaxed);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    let reference = reference.unwrap();
    assert_eq!(reference.len(), 32);
    for (number, event) in reference.events().iter().enumerate() {
        assert_eq!(event.keyword, format!("m{number}"));
    }
    assert!(total > 0);
    for ordinal in 1..=total {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = expansion_trace(span, 64);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.expect_err("trace growth must report a denied allocation");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(error.message.is_empty() || error.message.contains("trace"));
        let retry = expansion_trace(span, 64).unwrap();
        assert_eq!(retry.len(), reference.len());
        assert!(
            reference
                .events()
                .iter()
                .zip(retry.events())
                .all(|(a, b)| Arc::ptr_eq(a, b))
        );
    }
    assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
    println!("trace-allocation-ordinals {total}");
}

#[test]
fn wide_sequence_hint_recovers_from_each_optional_reservation_failure() {
    use parrot_scheme_rust::{DatumReader, Limits, LocatedDatum};
    const NAME: &str = "wide_sequence_hint_recovers_from_each_optional_reservation_failure";
    const CHILD: &str = "PARROT_SCHEME_WIDE_RESERVATION";
    const WIDTH: usize = 4097;
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["values", "locations"]);
        return;
    };
    let kind = allocation_mode(&mode);
    let bytes = WIDTH
        * if kind == "values" {
            size_of::<Datum>()
        } else {
            size_of::<LocatedDatum>()
        };
    let text = format!("#({}) 42", "#t ".repeat(WIDTH));
    let mut reader = DatumReader::new("wide.ss", &text, Limits::default()).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    if mode.ends_with(":persistent") {
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        reader = DatumReader::new("wide.ss", &text, Limits::default()).unwrap();
        assert_eq!(reader.read_next().unwrap().unwrap().children.len(), WIDTH);
    } else {
        let node = result.unwrap().unwrap();
        assert_eq!(node.children.len(), WIDTH);
        assert!(matches!(node.value, Datum::Vector(items) if items.len() == WIDTH));
    }
    assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
}

#[test]
fn datum_to_syntax_recovers_at_each_call_allocation() {
    const NAME: &str = "datum_to_syntax_recovers_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_DATUM_TO_SYNTAX_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["same", "different", "aggregate", "existing"]);
        return;
    };
    let kind = allocation_mode(&mode);
    limit_injection_to_current_thread();
    let input = match kind {
        "same" => "'anchor",
        "different" => "'+",
        "aggregate" => "'#((new-name . anchor) \"text\" #vu8(1 2 3))",
        "existing" => "#'anchor",
        _ => unreachable!(),
    };
    let init = format!("(define template #'anchor) (define input {input}) (define saved 'old)");
    let check = match kind {
        "same" => "(and (bound-identifier=? saved template) (eq? (syntax->datum saved) 'anchor))",
        "different" => "(and (free-identifier=? saved #'+) (eq? (syntax->datum saved) '+))",
        "aggregate" => "(equal? (syntax->datum saved) input)",
        "existing" => "(eq? saved input)",
        _ => unreachable!(),
    };
    check_call_recovery(
        "datum->syntax",
        &init,
        "(set! saved (datum->syntax template input))",
        "(eq? saved 'old)",
        check,
    );
}

#[test]
fn syntax_to_datum_recovers_at_each_call_allocation() {
    const NAME: &str = "syntax_to_datum_recovers_at_each_call_allocation";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_TO_DATUM_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["raw", "wrapped", "symbol"]);
        return;
    };
    limit_injection_to_current_thread();
    let input = match allocation_mode(&mode) {
        "raw" => "'#((a . 2) a #t)",
        "wrapped" => "#'#((a . 2) a #t)",
        "symbol" => "'a",
        _ => unreachable!(),
    };
    let init = format!("(define input {input}) (define saved 'old)");
    let check = if input == "'a" {
        "(eq? saved 'a)"
    } else {
        "(equal? saved '#((a . 2) a #t))"
    };
    check_call_recovery(
        "syntax->datum",
        &init,
        "(set! saved (syntax->datum input))",
        "(eq? saved 'old)",
        check,
    );
}

#[test]
fn counted_reader_prefix_recovers_at_each_optional_allocation() {
    use parrot_scheme_rust::{DatumReader, Limits, LocatedDatum};
    const NAME: &str = "counted_reader_prefix_recovers_at_each_optional_allocation";
    const CHILD: &str = "PARROT_SCHEME_PREFIX_RESERVATION";
    const WIDTH: usize = 16385;
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["values", "positions", "transfer"]);
        return;
    };
    let site = allocation_mode(&mode);
    let text = format!("#({}) 42", "\"abcdef\" ".repeat(WIDTH));
    let mut reader = DatumReader::new("prefix.ss", &text, Limits::default()).unwrap();
    let values_bytes = WIDTH * size_of::<Datum>();
    let positions_bytes = WIDTH * size_of::<LocatedDatum>();
    let bytes = match site {
        "values" => values_bytes,
        "positions" => positions_bytes,
        "transfer" => {
            // The transfer owns the two old iterators only after both new buffers exist.
            PRELUDE_BYTES.store(positions_bytes, Ordering::Relaxed);
            PRELUDE_REMAINING.store(1, Ordering::Relaxed);
            size_of::<std::vec::IntoIter<Datum>>() + size_of::<std::vec::IntoIter<LocatedDatum>>()
        }
        _ => unreachable!(),
    };
    limit_injection_to_current_thread();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let read = reader.read_next();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    let node = if mode.ends_with(":persistent") {
        assert_eq!(read.unwrap_err().kind, ErrorKind::Resource);
        reader = DatumReader::new("prefix.ss", &text, Limits::default()).unwrap();
        reader.read_next().unwrap().unwrap()
    } else {
        read.unwrap().unwrap()
    };
    let Datum::Vector(items) = &node.value else {
        panic!("expected vector")
    };
    assert_eq!(items.len(), WIDTH);
    assert_eq!(node.children.len(), WIDTH);
    for (value, child) in items.iter().zip(&node.children) {
        assert!(matches!(value, Datum::String(s) if s == "abcdef"));
        assert_eq!(value, &child.value);
        assert_eq!(
            &text[child.span.start_byte..child.span.end_byte],
            "\"abcdef\""
        );
    }
    assert_eq!(reader.read_next().unwrap().unwrap().value.write(), "42");
}

#[cfg(feature = "std")]
#[test]
fn submission_generation_allocation_failure_preserves_the_previous_identity() {
    const NAME: &str = "submission_generation_allocation_failure_preserves_the_previous_identity";
    const CHILD: &str = "PARROT_SCHEME_GENERATION_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["source", "call"]);
        return;
    };
    limit_injection_to_current_thread();
    let case = allocation_mode(&mode);
    let session = || {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        let result = vm.eval("(define kept 41) (lambda () (+ kept 1))").unwrap();
        (vm, result.objects[0].clone())
    };

    let denied = if case == "source" {
        // 已被宿主保留的上一代身份需要更换。读入器在准备提交的末尾取得新身份。
        let (mut reference, _) = session();
        let identity = reference.execution_identity();
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let prepared = reference.prepare_named("next.ss", "(+ kept 1)");
        ACTIVE.store(false, Ordering::Relaxed);
        drop(prepared.unwrap());
        assert!(!identity.same_generation(&reference.execution_identity()));
        let shared = PRINT_ALLOCATION.swap(0, Ordering::Relaxed);
        let (mut exclusive, _) = session();
        ACTIVE.store(true, Ordering::Relaxed);
        let prepared = exclusive.prepare_named("next.ss", "(+ kept 1)");
        ACTIVE.store(false, Ordering::Relaxed);
        drop(prepared.unwrap());
        let unshared = PRINT_ALLOCATION.swap(0, Ordering::Relaxed);
        assert_eq!(shared, unshared + 1);
        shared
    } else {
        // 已保活的过程与零个参数均可直接读取，第一处分配是提交代号。
        1
    };
    assert!(denied > 0);
    let (mut vm, procedure) = session();
    let before = vm.execution_identity();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(denied, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let failure = if case == "source" {
        vm.prepare_named("next.ss", "(+ kept 1)").map(drop)
    } else {
        vm.call_value(&procedure, &[]).map(drop)
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let failure = failure.unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    if mode.ends_with(":persistent") {
        assert!(failure.message.is_empty());
        assert!(LATER_DENIALS.load(Ordering::Relaxed) > 0);
    } else {
        assert_eq!(failure.message, "Execution generation allocation failed");
    }
    assert_eq!(before, vm.execution_identity());
    let value = if case == "source" {
        vm.eval_named("next.ss", "(+ kept 1)").unwrap()
    } else {
        vm.call_value(&procedure, &[]).unwrap()
    };
    assert_eq!(value.values, ["42"]);
    let after = vm.execution_identity();
    assert!(before.same_fiber(&after));
    assert!(!before.same_generation(&after));
}

#[cfg(feature = "std")]
#[test]
fn registered_wait_can_retry_after_reservation_allocation_failure() {
    use parrot_scheme_rust::host_contract::{Declaration, Effect, HostFunctionSpec, ThreadPolicy};
    use parrot_scheme_rust::host_registry::{
        HostAuthority, HostIdentity, HostRegistry, RegisteredOutcome,
    };
    use parrot_scheme_rust::{Clock, Engine, EngineConfig, FiberState};
    use std::sync::Arc;
    use std::time::Duration;

    const NAME: &str = "registered_wait_can_retry_after_reservation_allocation_failure";
    const CHILD: &str = "PARROT_SCHEME_REGISTERED_WAIT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["identity", "capacity", "close"]);
        return;
    };
    let (allocation, message) = match allocation_mode(&mode) {
        "identity" => (1, "Host suspension identity allocation failed"),
        "capacity" => (2, "Cannot reserve host suspension"),
        "close" => (3, "Pending close hook allocation failed"),
        _ => unreachable!(),
    };
    struct Manual;
    impl Clock for Manual {
        fn now(&self) -> u64 {
            0
        }
    }
    let wait = Duration::from_secs(30);
    let registry = HostRegistry::new(|| false);
    let spec = HostFunctionSpec::new(Declaration {
        capability: "probe.wait".into(),
        effect: Effect::Pure,
        thread: ThreadPolicy::Owner,
        minimum_arguments: 0,
        arguments: vec![],
        results: vec![],
        cost_units: 1,
        maximum_wait: wait,
    })
    .unwrap();
    let closes = Arc::new(AtomicUsize::new(0));
    let counted = closes.clone();
    let function = registry
        .asynchronous(spec, move |call, _| {
            limit_injection_to_current_thread();
            COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(allocation, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            let rejected = call.pending(
                wait,
                || panic!("未登记的取消回调"),
                || panic!("未登记的关闭回调"),
            );
            ACTIVE.store(false, Ordering::Relaxed);
            let error = rejected.err().expect("应报告所注入的申请失败");
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(error.kind, ErrorKind::Resource);
            check_diagnostic(&error, Some(message));
            let completed = counted.clone();
            let pending = call.pending(
                wait,
                || panic!("操作已成功"),
                move || {
                    completed.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                },
            )?;
            assert!(pending.succeed(vec![])?);
            Ok(RegisteredOutcome::Pending(pending))
        })
        .unwrap();
    let library = NativeLibrary::new(
        "test allocation",
        vec![1],
        [("probe".into(), function)].into(),
    )
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        native_libraries: vec![library],
        ..EngineConfig::default()
    });
    let id = HostIdentity::new(&engine, "test".into(), "try".into(), 1).unwrap();
    let authority = HostAuthority::new(
        id,
        "trace".into(),
        ["probe.wait".into()].into(),
        1,
        wait,
        Arc::new(Manual),
    )
    .unwrap();
    let fiber = engine
        .start("(import (rnrs) (test allocation)) (probe) 42")
        .unwrap();
    let _binding = registry.bind(&fiber, authority.clone()).unwrap();
    while matches!(
        fiber.run_slice(256).unwrap(),
        FiberState::Ready | FiberState::Waiting
    ) {}
    assert_eq!(fiber.result().unwrap().values, ["42"]);
    assert_eq!(authority.remaining_units(), 0);
    authority.revoke();
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[cfg(feature = "std")]
#[test]
fn host_binding_scope_publication_recovers_after_allocator_denial() {
    use parrot_scheme_rust::host_bindings::{BindingFactory, HostBindings};
    use parrot_scheme_rust::host_registry::{Binding, HostAuthority, HostIdentity, HostRegistry};
    use parrot_scheme_rust::{Clock, Engine, Fiber, Result};
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    const NAME: &str = "host_binding_scope_publication_recovers_after_allocator_denial";
    const CHILD: &str = "PARROT_SCHEME_HOST_BINDING_SCOPE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["scope", "entries"]);
        return;
    };
    let mode = allocation_mode(&mode);

    struct Manual;
    impl Clock for Manual {
        fn now(&self) -> u64 {
            0
        }
    }
    struct StaticBinding(Arc<Binding>);
    impl BindingFactory for StaticBinding {
        fn open(&self, _: &Fiber) -> Result<Arc<Binding>> {
            Ok(self.0.clone())
        }
    }
    fn setup() -> (Engine, HostBindings, Fiber) {
        let mut engine = Engine::default();
        let registry = HostRegistry::with_manual_deadlines(|| false);
        let identity =
            HostIdentity::new(&engine, "scope-allocation".into(), "attempt".into(), 1).unwrap();
        let authority = HostAuthority::new(
            identity,
            "scope".into(),
            BTreeSet::new(),
            1,
            Duration::from_secs(30),
            Arc::new(Manual),
        )
        .unwrap();
        let fiber = engine.start("42").unwrap();
        let binding = Arc::new(registry.bind(&fiber, authority).unwrap());
        let plan = HostBindings::new(vec![Arc::new(StaticBinding(binding))]).unwrap();
        (engine, plan, fiber)
    }

    limit_injection_to_current_thread();
    // The publication owner and its pre-reserved Entry vector are the only two
    // allocations in the successful one-factory path. Calibrate this in the
    // child so the denial below remains independent of unrelated test setup.
    let (_engine, plan, fiber) = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let scope = plan.open(&fiber, || false).unwrap();
    ACTIVE.store(false, Ordering::Relaxed);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    scope.close().unwrap();
    assert!(
        total >= 2,
        "expected publication and entry allocations, got {total}"
    );

    let (_engine, plan, fiber) = setup();
    let (ordinal, message) = match mode {
        "scope" => (1, "Host binding scope allocation failed"),
        "entries" => (2, "Cannot reserve host bindings"),
        _ => unreachable!(),
    };
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let failure = match plan.open(&fiber, || false) {
        Ok(_) => panic!("allocation must be refused"),
        Err(failure) => failure,
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    check_diagnostic(&failure, Some(message));
}

#[cfg(feature = "std")]
#[test]
fn host_registry_close_flag_allocation_recovers_for_root_and_command_bindings() {
    use parrot_scheme_rust::host_registry::{HostAuthority, HostIdentity, HostRegistry};
    use parrot_scheme_rust::{Clock, Engine, ErrorKind, FiberState};
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    const NAME: &str = "host_registry_close_flag_allocation_recovers_for_root_and_command_bindings";
    const CHILD: &str = "PARROT_SCHEME_HOST_REGISTRY_CLOSE_FLAG_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["ordinary", "scoped"]);
        return;
    };
    let mode = allocation_mode(&mode);
    struct Manual;
    impl Clock for Manual {
        fn now(&self) -> u64 {
            0
        }
    }
    fn authority(engine: &Engine) -> parrot_scheme_rust::SharedHandle<HostAuthority> {
        let id = HostIdentity::new(engine, "close-flag".into(), "attempt".into(), 1).unwrap();
        HostAuthority::new(
            id,
            "close-flag".into(),
            BTreeSet::new(),
            10,
            Duration::from_secs(30),
            Arc::new(Manual),
        )
        .unwrap()
    }

    let mut engine = Engine::default();
    let registry = HostRegistry::with_manual_deadlines(|| false);
    let fiber = engine.start("42").unwrap();
    let authority = authority(&engine);
    let scope = if mode == "scoped" {
        Some(
            registry
                .enroll_scoped(&fiber, |_| Ok(None))
                .expect("scope setup must succeed before injection"),
        )
    } else {
        None
    };

    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let failure = match mode {
        "ordinary" => match registry.bind(&fiber, authority.clone()) {
            Ok(_) => panic!("ordinary binding allocation must be refused"),
            Err(error) => error,
        },
        "scoped" => match scope.as_ref().unwrap().bind(authority.clone()) {
            Ok(_) => panic!("command binding allocation must be refused"),
            Err(error) => error,
        },
        _ => unreachable!(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    let expected = if mode == "ordinary" {
        "Host binding close flag allocation failed"
    } else {
        "Command binding close flag allocation failed"
    };
    check_diagnostic(&failure, Some(expected));

    // 持续拒绝只覆盖失败分支；释放注入后清除探针状态，验证原注册表仍可重试。
    PERSISTENT.store(false, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    LATER_DENIALS.store(0, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(false, Ordering::Relaxed);

    let binding = match mode {
        "ordinary" => registry.bind(&fiber, authority).unwrap(),
        "scoped" => scope.as_ref().unwrap().bind(authority).unwrap(),
        _ => unreachable!(),
    };
    binding.close();
    if let Some(scope) = scope {
        scope.close();
    }
    assert_eq!(fiber.state(), FiberState::Ready);
}

#[cfg(feature = "std")]
#[test]
fn scoped_enrollment_route_allocations_recover_after_denial() {
    use parrot_scheme_rust::host_registry::HostRegistry;
    use parrot_scheme_rust::{Engine, ErrorKind};

    const NAME: &str = "scoped_enrollment_route_allocations_recover_after_denial";
    const CHILD: &str = "PARROT_SCHEME_SCOPED_ENROLLMENT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["all"]);
        return;
    };
    let persistent = mode.ends_with(":persistent");
    PERSISTENT.store(persistent, Ordering::Relaxed);
    limit_injection_to_current_thread();

    fn setup() -> (Engine, HostRegistry, parrot_scheme_rust::Fiber) {
        let mut engine = Engine::default();
        let registry = HostRegistry::with_manual_deadlines(|| false);
        let fiber = engine.start("42").unwrap();
        (engine, registry, fiber)
    }

    let (_engine, registry, fiber) = setup();
    // All enrollment storage is fallible, including the two weak-life blocks.
    // Count every request instead of skipping an old std Arc layout.
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let scope = registry
        .enroll_scoped(&fiber, |_| Ok(None))
        .expect("route calibration must succeed");
    ACTIVE.store(false, Ordering::Relaxed);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    scope.close();
    assert!(
        total >= 2,
        "expected key and route allocations, got {total}"
    );

    let ordinals = 1..=total;
    let mut saw_life = false;
    let mut saw_key = false;
    let mut saw_route = false;
    for ordinal in ordinals {
        let (_engine, registry, fiber) = setup();
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let failure = match registry.enroll_scoped(&fiber, |_| Ok(None)) {
            Ok(_) => panic!("scoped enrollment allocation must be refused at ordinal {ordinal}"),
            Err(error) => error,
        };
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(failure.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        if failure.message == "Host enrollment allocation failed" {
            saw_life = true;
        }
        if failure.message == "Command enrollment key allocation failed" {
            saw_key = true;
        }
        if failure.message == "Command enrollment route allocation failed" {
            saw_route = true;
        }
        // The failed publication must leave no scope/enrollment reservation.
        let retry = registry
            .enroll_scoped(&fiber, |_| Ok(None))
            .expect("same Fiber must be reusable after route allocation failure");
        retry.close();
    }
    if !persistent {
        assert!(saw_life, "lifetime allocation was not covered");
        assert!(saw_key, "key allocation was not covered");
        assert!(saw_route, "route allocation was not covered");
    }
}

#[test]
fn source_text_and_index_handles_recover_after_allocator_denial() {
    use parrot_scheme_rust::{Cancellation, DatumReader, Limits};
    const CHILD: &str = "PARROT_SCHEME_SOURCE_CONTROL_OOM";
    const NAME: &str = "source_text_and_index_handles_recover_after_allocator_denial";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["text", "name", "digest", "index"]);
        return;
    };
    let handle = allocation_mode(&mode);
    let source = " ".repeat(255) + "42";

    let token = Cancellation::default();
    let mut vm = Vm::default();
    vm.eval("(define kept 41)").unwrap();
    let limits = Limits::default();
    let name = String::from("x");
    limit_injection_to_current_thread();
    // 输入足够宽，位置索引的 Vec 缓冲区与单个控制块有不同的布局。
    if handle == "digest" {
        EXACT_BYTES.store(64, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    } else {
        EXACT_BYTES.store(
            core::mem::size_of::<usize>() + core::mem::size_of::<String>(),
            Ordering::Relaxed,
        );
        PAYLOAD_ALIGNMENT.store(core::mem::align_of::<usize>(), Ordering::Relaxed);
        let skip = match handle {
            "text" => 0,
            "name" => 1,
            "index" => 2,
            _ => unreachable!(),
        };
        SKIP_EXACT_MATCHES.store(skip, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let result = DatumReader::with_cancellation(name, &source, limits, token);
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result
        .err()
        .expect("selected source control block must fail");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    if !PERSISTENT.load(Ordering::Relaxed) {
        let expected = match handle {
            "text" => "Cannot retain source text",
            "name" => "Cannot retain source name",
            "digest" => "Cannot allocate source digest",
            "index" => "Cannot retain source index",
            _ => unreachable!(),
        };
        assert_eq!(error.message, expected);
    }
    let units: Vec<_> = source.encode_utf16().collect();
    let mut retry = DatumReader::from_utf16("x", &units, Limits::default()).unwrap();
    let datum = retry.read_next().unwrap().unwrap();
    assert_eq!(datum.span.start_byte, 255);
    assert_eq!(datum.span.column, 256);
    assert_eq!(retry.source().identity().slice(&datum.span).unwrap(), "42");
    assert!(retry.read_next().unwrap().is_none());
    assert_eq!(vm.eval("(+ kept 1)").unwrap().values, ["42"]);
}

#[test]
fn named_library_registration_recovers_from_name_allocation_failure() {
    const TEST: &str = "named_library_registration_recovers_from_name_allocation_failure";
    const CHILD: &str = "PARROT_SCHEME_LIBRARY_NAME_FAILURE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["first", "retained"]);
        return;
    };
    let site = allocation_mode(&mode);
    let name = "库".repeat(253);
    let library = "(library (registered) (export answer) (import (rnrs)) (define answer 42))";
    let program = "(import (rnrs) (registered)) answer";
    let mut vm = Vm::default();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(name.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    if site == "retained" {
        SKIP_EXACT_MATCHES.store(1, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let registration = vm.add_library_source_named(&name, library);
    ACTIVE.store(false, Ordering::Relaxed);
    if site == "first" {
        assert_eq!(registration.unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), name.len());
        assert!(vm.eval(program).is_err());
        assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
        vm.add_library_source_named(&name, library).unwrap();
    } else {
        registration.unwrap();
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    }
    assert_eq!(vm.eval(program).unwrap().values, ["42"]);
}

#[test]
fn borrowed_submission_and_inspection_names_recover_after_denial() {
    use parrot_scheme_rust::{Cancellation, CompilationInspector, Limits};
    use std::collections::BTreeMap;
    const TEST: &str = "borrowed_submission_and_inspection_names_recover_after_denial";
    const CHILD: &str = "PARROT_SCHEME_BORROWED_ENTRY_NAME";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            TEST,
            CHILD,
            &["submission", "inspect", "library", "input-status"],
        );
        return;
    };
    let site = allocation_mode(&mode);
    let name = "输入".repeat(131);
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 41)").unwrap();
    let mut libraries = BTreeMap::new();
    if site == "library" {
        libraries.insert(
            name.clone(),
            "(library (input) (export n) (import (rnrs)) (define n 42))".to_owned(),
        );
    }
    let call = |vm: &mut Vm| -> parrot_scheme_rust::Result<()> {
        if site == "input-status" {
            let status = vm.inspect_input(&name, "(set! kept 99)")?;
            assert_eq!(status, parrot_scheme_rust::InputStatus::Complete);
            return Ok(());
        }
        if site == "submission" {
            return vm.prepare_named(&name, "(set! kept 99)").map(drop);
        }
        let (input, source) = if site == "inspect" {
            (name.as_str(), "(+ 40 2)")
        } else {
            ("main.ss", "(import (rnrs) (input)) n")
        };
        CompilationInspector::disassemble(
            input,
            source,
            &libraries,
            Limits::default(),
            Cancellation::default(),
        )
        .map(drop)
    };
    limit_injection_to_current_thread();
    EXACT_BYTES.store(name.len(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = call(&mut vm);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), name.len());
    call(&mut vm).unwrap();
    assert_eq!(vm.eval("(+ kept 1)").unwrap().values, ["42"]);
}

#[test]
fn host_type_and_reference_errors_survive_allocation_denial() {
    const NAME: &str = "host_type_and_reference_errors_survive_allocation_denial";
    const CHILD: &str = "PARROT_SCHEME_REFERENCE_ERROR";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "token", "invalid", "foreign", "export", "object", "other-vm",
            ],
        );
        return;
    };
    let site = allocation_mode(&mode);
    let mut vm = Vm::default();
    let old = HostType::<u64>::new("typed-ref").unwrap();
    let other = HostType::<u64>::new("typed-ref").unwrap();
    let saved = old.wrap(41).unwrap();
    let root = vm.import_reference(saved.clone()).unwrap();
    let number = vm.import_value(&Datum::Boolean(true), true).unwrap();
    let object = vm
        .import_value(&Datum::String("sample".into()), true)
        .unwrap();
    let mut another_vm = Vm::default();
    let other_root = another_vm
        .import_value(&Datum::Boolean(false), true)
        .unwrap();
    limit_injection_to_current_thread();
    ACTIVE.store(true, Ordering::Relaxed);
    let result = match site {
        "token" => HostType::<u64>::new("typed-ref").map(drop),
        "invalid" => HostType::<u64>::new("").map(drop),
        "foreign" => other.unwrap(&saved).map(|_| ()),
        "export" => vm.export_reference(&number).map(drop),
        "object" => vm.export_reference(&object).map(drop),
        "other-vm" => vm.export_reference(&other_root).map(drop),
        _ => unreachable!(),
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    let expected = match site {
        "token" => ErrorKind::Resource,
        "invalid" => ErrorKind::Range,
        "other-vm" => ErrorKind::State,
        _ => ErrorKind::Type,
    };
    assert_eq!(error.kind, expected);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    if site != "token" || mode.ends_with(":persistent") {
        assert!(error.message.is_empty());
    } else {
        assert_eq!(error.message, "Host reference type token allocation failed");
    }
    assert!(!other.accepts(&saved));
    assert_eq!(
        *old.clone()
            .unwrap(&vm.export_reference(&root).unwrap())
            .unwrap(),
        41
    );
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
    assert!(HostType::<u64>::new("typed-ref").is_ok());
}

#[test]
fn host_reference_wrap_allocation_failure_recovers_without_panic() {
    const NAME: &str = "host_reference_wrap_allocation_failure_recovers_without_panic";
    const CHILD: &str = "PARROT_SCHEME_REFERENCE_WRAP";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["payload", "reference"]);
        return;
    };
    let site = allocation_mode(&mode);
    let token = HostType::<usize>::new("wrap-recovery").unwrap();
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(
        match site {
            "payload" => 1,
            "reference" => 3,
            _ => unreachable!(),
        },
        Ordering::Relaxed,
    );
    THRESHOLD.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = token.wrap(42);
    ACTIVE.store(false, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(false, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    THRESHOLD.store(0, Ordering::Relaxed);
    let error = result.expect_err("host reference allocation should be rejected");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    if PERSISTENT.load(Ordering::Relaxed) {
        assert!(error.message.is_empty());
    } else {
        assert_eq!(
            error.message,
            match site {
                "payload" => "Host reference payload allocation failed",
                "reference" => "Host reference allocation failed",
                _ => unreachable!(),
            }
        );
    }
    PERSISTENT.store(false, Ordering::Relaxed);
    let reference = token
        .wrap(42)
        .expect("host reference must recover after denial");
    let mut vm = Vm::default();
    let root = vm.import_reference(reference).unwrap();
    assert_eq!(
        *token.unwrap(&vm.export_reference(&root).unwrap()).unwrap(),
        42
    );
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn diagnostic_text_allocation_failure_preserves_error_kind_and_vm_values() {
    use parrot_scheme_rust::{
        Number,
        host_contract::{Kind, Schema},
    };

    const NAME: &str = "diagnostic_text_allocation_failure_preserves_error_kind_and_vm_values";
    const CHILD: &str = "PARROT_SCHEME_DIAGNOSTIC_TEXT";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "schema",
                "integer",
                "index",
                "car",
                "cdr",
                "vector-read-type",
                "vector-read-range",
                "vector-write-type",
                "vector-write-range",
                "vector-immutable",
                "mutability",
            ],
        );
        return;
    };
    let site = allocation_mode(&mode);
    let mut vm = Vm::default();
    let n = Number::integer(7);
    let number = vm.import_value(&Datum::Number(n.clone()), false).unwrap();
    let vector = Datum::Vector(vec![Datum::Boolean(true)]);
    let writable = vm.import_value(&vector, true).unwrap();
    let immutable = vm.import_value(&vector, false).unwrap();
    let mut attempt = || match site {
        "schema" => Schema::new(Kind::Any, 1_048_577).map(drop),
        "integer" => Number::Inexact(0.5).as_integer().map(drop),
        "index" => n.as_index(1).map(drop),
        "car" => vm.pair_car(&writable).map(drop),
        "cdr" => vm.pair_cdr(&writable).map(drop),
        "vector-read-type" => vm.vector_ref(&number, 0).map(drop),
        "vector-read-range" => vm.vector_ref(&writable, 1).map(drop),
        "vector-write-type" => vm.set_vector_ref(&number, 0, &number),
        "vector-write-range" => vm.set_vector_ref(&writable, 1, &number),
        "vector-immutable" => vm.set_vector_ref(&immutable, 0, &number),
        "mutability" => vm.value_is_mutable(&number).map(drop),
        _ => unreachable!(),
    };
    let normal = attempt().unwrap_err();
    assert!(!normal.message.is_empty());
    limit_injection_to_current_thread();
    EXACT_BYTES.store(normal.message.len(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = attempt();
    ACTIVE.store(false, Ordering::Relaxed);
    let denied = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), normal.message.len());
    assert_eq!(denied.kind, normal.kind);
    assert!(denied.message.is_empty());
    let restored = attempt().unwrap_err();
    assert_eq!(
        (restored.kind, restored.message),
        (normal.kind, normal.message)
    );
    assert_eq!(vm.export_value(&writable).unwrap(), vector);
    assert_eq!(vm.export_value(&immutable).unwrap(), vector);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn formatted_unbound_error_survives_a_denied_message_growth() {
    const NAME: &str = "formatted_unbound_error_survives_a_denied_message_growth";
    const CHILD: &str = "PARROT_SCHEME_FORMATTED_ERROR";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["unbound"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "unbound");
    let identifier = "unbound-name".repeat(103);
    let message = format!("Unbound identifier: {identifier}");
    let mut vm = Vm::default();
    assert_eq!(vm.eval(&identifier).unwrap_err().message, message);
    vm.start(&identifier).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(message.len(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let attempt = loop {
        match vm.run_slice(1) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            other => break other,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = attempt.expect_err("expected an unbound identifier");
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), message.len());
    assert_eq!(error.kind, ErrorKind::Unbound);
    assert!(error.message.is_empty());
    assert_eq!(vm.eval(&identifier).unwrap_err().message, message);
    assert_eq!(vm.eval("(+ 40 2)").unwrap().values, ["42"]);
}

#[test]
fn buffered_datum_utf8_allocation_failure_keeps_the_input() {
    const NAME: &str = "buffered_datum_utf8_allocation_failure_keeps_the_input";
    const CHILD: &str = "PARROT_SCHEME_BUFFERED_DATUM_UTF8";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["text"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "text");
    const UTF8_BYTES: usize = 8209 * 'λ'.len_utf8() + 3;
    let mut vm = Vm::default();
    vm.eval(r#"(define p (open-string-input-port (string-append (make-string 8209 #\λ) " #f")))"#)
        .unwrap();
    vm.register("arm-reader-buffer", |_| {
        EXACT_BYTES.store(UTF8_BYTES, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(align_of::<u8>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        Ok(Datum::Boolean(true))
    })
    .unwrap();
    let result = vm.eval("(arm-reader-buffer) (get-datum p)");
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), UTF8_BYTES);
    check_diagnostic(&error, Some("Reader token text allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(port-position p)").unwrap().values, ["0"]);
    assert_eq!(
        vm.eval("(string-length (symbol->string (read p)))")
            .unwrap()
            .values,
        ["8209"]
    );
    assert_eq!(vm.eval("(get-datum p)").unwrap().values, ["#f"]);
}

#[test]
fn cancellation_storage_returns_resource_on_denial() {
    use parrot_scheme_rust::{Cancellation, LibrarySet, Limits};
    const NAME: &str = "cancellation_storage_returns_resource_on_denial";
    const CHILD: &str = "PARROT_SCHEME_CANCEL_INIT_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["token", "vm", "arguments"]);
        return;
    };
    let site = allocation_mode(&mode);
    let selection = LibrarySet::only(&["programs"]).unwrap();
    let limits = Limits::default();
    limit_injection_to_current_thread();
    if site == "token" || site == "vm" {
        ACTIVE.store(true, Ordering::Relaxed);
        let denied = Cancellation::try_new();
        ACTIVE.store(false, Ordering::Relaxed);
        let token_bytes = FAILED_BYTES.swap(0, Ordering::Relaxed);
        assert_ne!(token_bytes, 0);
        check_diagnostic(
            &denied.unwrap_err(),
            Some("Cancellation token allocation failed"),
        );
        if site == "vm" {
            EXACT_BYTES.store(token_bytes, Ordering::Relaxed);
            // In the core profile the first equally-sized block belongs to heap slot bookkeeping.
            #[cfg(not(feature = "std"))]
            SKIP_EXACT_MATCHES.store(1, Ordering::Relaxed);
        }
    } else {
        assert_eq!(site, "arguments");
        EXACT_BYTES.store(std::mem::size_of::<String>(), Ordering::Relaxed);
        // 唤醒控制块已改为单次共享申请，不再先申请与 String 同尺寸的 Box。
        // 第一次匹配现在就是参数向量；诊断断言确保没有误命中其它初始化。
    }
    if site != "token" {
        PAYLOAD_ALIGNMENT.store(std::mem::align_of::<usize>(), Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let denied = Vm::with_libraries(limits, selection.clone());
        ACTIVE.store(false, Ordering::Relaxed);
        let err = denied.err().expect("VM allocation denial");
        assert_eq!(err.kind, ErrorKind::Resource);
        check_diagnostic(
            &err,
            Some(if site == "vm" {
                "Cancellation token allocation failed"
            } else {
                "Program argument storage unavailable"
            }),
        );
    }
    let token = Cancellation::try_new().unwrap();
    token.cancel();
    let flag = token.shared_flag();
    assert!(flag.load(Ordering::Acquire));
    flag.store(false, Ordering::Release);
    assert!(!token.is_cancelled());
    assert!(std::sync::Arc::ptr_eq(&flag, &token.clone().shared_flag()));
    let mut fresh = Vm::with_libraries(Limits::default(), selection).unwrap();
    assert_eq!(
        fresh.eval("(command-line)").unwrap().values,
        ["(\"embedded.ss\")"]
    );
}

#[test]
fn preallocated_signal_flags_export_without_allocating() {
    use parrot_scheme_rust::Cancellation;
    use std::sync::Arc;
    const TEST: &str = "preallocated_signal_flags_export_without_allocating";
    const CHILD: &str = "PARROT_SCHEME_SIGNAL_EXPORT";
    if std::env::var_os(CHILD).is_none() {
        run_container_children(TEST, CHILD, &["export"]);
        return;
    }
    let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let supplied = Cancellation::try_with_shared_flag(flag.clone()).unwrap();
    let legacy = Cancellation::default();
    assert!(supplied.is_cancelled());
    limit_injection_to_current_thread();
    PERSISTENT.store(true, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let a = supplied.shared_flag();
    let b = legacy.shared_flag();
    let c = legacy.clone().shared_flag();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    assert!(Arc::ptr_eq(&a, &flag));
    assert!(Arc::ptr_eq(&b, &c));
    flag.store(false, Ordering::Release);
    assert!(!supplied.is_cancelled());
    supplied.cancel();
    assert!(flag.load(Ordering::Acquire));
}

#[test]
fn retained_source_identity_allocation_recovers_at_public_entries() {
    use parrot_scheme_rust::{DatumReader, Limits};
    const TEST: &str = "retained_source_identity_allocation_recovers_at_public_entries";
    const CHILD: &str = "PARROT_SCHEME_SOURCE_IDENTITY_DENIAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["reader", "submission"]);
        return;
    };
    let site = allocation_mode(&mode);
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 41)").unwrap();
    let name = "identity.ss".to_owned();
    limit_injection_to_current_thread();
    // 源码摘要有 64 个十六进制字节。其后的第一次分配用于共享完整源码修订。
    PRELUDE_ALIGNMENT.store(1, Ordering::Relaxed);
    PRELUDE_BYTES.store(64, Ordering::Relaxed);
    PRELUDE_REMAINING.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = if site == "reader" {
        DatumReader::from_utf8(name, b"42", Limits::default()).map(drop)
    } else {
        vm.prepare_named(&name, "(set! kept 0)").map(drop)
    };
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Cannot retain source identity"));
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    let mut retry = DatumReader::from_utf8("identity.ss", b"42", Limits::default()).unwrap();
    let item = retry.read_next().unwrap().unwrap();
    assert_eq!(retry.source().identity().slice(&item.span).unwrap(), "42");
    assert_eq!(vm.eval("(+ kept 1)").unwrap().values, ["42"]);
}

#[test]
fn library_exports_recover_before_publishing_partial_names() {
    const TEST: &str = "library_exports_recover_before_publishing_partial_names";
    const CHILD: &str = "PARROT_SCHEME_EXPORT_STORAGE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["plain", "local", "external", "table"]);
        return;
    };
    let long = "z".repeat(239);
    let kind = allocation_mode(&mode);
    let (export, defined, visible) = match kind {
        "plain" => (long.clone(), long.as_str(), long.as_str()),
        "local" => (format!("(rename ({long} answer))"), long.as_str(), "answer"),
        "external" => (format!("(rename (answer {long}))"), "answer", long.as_str()),
        "table" => {
            let aliases = (0..65)
                .map(|i| format!(" (answer a{i})"))
                .collect::<String>();
            (format!("(rename{aliases})"), "answer", "a64")
        }
        _ => unreachable!(),
    };
    let source = format!(
        "(library (kit) (export {export}) (import (rnrs)) (define {defined} 42))          (import (rnrs) (kit)) {visible}"
    );
    let mut vm = Vm::default();
    let mut input = vm.prepare_named("exports.ss", &source).unwrap();
    assert!(
        input
            .read_slice(std::num::NonZeroUsize::MAX)
            .unwrap()
            .is_ready()
    );
    limit_injection_to_current_thread();
    if kind == "table" {
        EXACT_BYTES.store(
            128 * std::mem::size_of::<(String, Option<String>)>(),
            Ordering::Relaxed,
        );
        PAYLOAD_ALIGNMENT.store(std::mem::align_of::<String>(), Ordering::Relaxed);
    } else {
        EXACT_BYTES.store(long.len(), Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let result = input.start();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    let expected = if kind == "table" {
        "Cannot retain library exports"
    } else {
        "Syntax identifier text allocation failed"
    };
    check_diagnostic(&error, Some(expected));
    assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
    assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
}

#[test]
fn compilation_recovers_when_native_identifiers_cannot_be_retained() {
    const TEST: &str = "compilation_recovers_when_native_identifiers_cannot_be_retained";
    const CHILD: &str = "PARROT_SCHEME_NATIVE_REALM_NAME";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["component", "export", "list"]);
        return;
    };
    let kind = allocation_mode(&mode);
    let long_name = "n".repeat(239);
    let components = (0..37).map(|i| format!("a{i}")).collect::<Vec<_>>();
    let library_name = match kind {
        "component" => format!("kit {long_name}"),
        "list" => components.join(" "),
        _ => "kit".to_string(),
    };
    let export = if kind == "export" {
        &long_name
    } else {
        "answer"
    };
    let function = NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(42)?])).unwrap();
    let native = NativeLibrary::new(
        &library_name,
        vec![1],
        BTreeMap::from([(export.to_string(), function)]),
    )
    .unwrap();
    let mut vm = Vm::default();
    vm.add_native_library(native).unwrap();
    let mut input = vm
        .prepare_named("native.ss", "(import (rnrs base)) 42")
        .unwrap();
    assert!(
        input
            .read_slice(std::num::NonZeroUsize::MAX)
            .unwrap()
            .is_ready()
    );
    limit_injection_to_current_thread();
    let (size, align, message) = if kind == "list" {
        (
            components.len() * size_of::<String>(),
            align_of::<String>(),
            "Cannot retain library name",
        )
    } else {
        (
            long_name.len(),
            1,
            "Syntax identifier text allocation failed",
        )
    };
    EXACT_BYTES.store(size, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = input.start();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some(message));
    vm.try_collect_garbage().unwrap();
    let retry = format!("(import ({library_name} (1))) ({export})");
    assert_eq!(vm.eval(&retry).unwrap().values, ["42"]);
}

#[test]
fn standard_import_reuses_the_checked_name_table_and_recovers_after_denial() {
    use parrot_scheme_rust::LibrarySet;
    const TEST: &str = "standard_import_reuses_the_checked_name_table_and_recovers_after_denial";
    const CHILD: &str = "PARROT_SCHEME_STANDARD_NAME_TABLE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["first", "subsequent"]);
        return;
    };
    let first = allocation_mode(&mode) == "first";
    let parts = vec!["unknown"; 36];
    let source = format!("(import (rnrs {})) 0", parts.join(" "));
    let mut vm = Vm::with_libraries(Default::default(), LibrarySet::only(&[]).unwrap()).unwrap();
    let mut input = vm.prepare_named("names.ss", &source).unwrap();
    assert!(
        input
            .read_slice(std::num::NonZeroUsize::MAX)
            .unwrap()
            .is_ready()
    );
    limit_injection_to_current_thread();
    EXACT_BYTES.store((parts.len() + 1) * size_of::<&str>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<&str>(), Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(usize::from(!first), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = input.start();
    ACTIVE.store(false, Ordering::Relaxed);
    let err = result.unwrap_err();
    if first {
        assert_eq!(
            FAILED_BYTES.load(Ordering::Relaxed),
            (parts.len() + 1) * size_of::<&str>()
        );
        assert_eq!(err.kind, ErrorKind::Resource);
        check_diagnostic(&err, Some("Cannot retain library name components"));
    } else {
        assert_eq!(SKIP_EXACT_MATCHES.load(Ordering::Relaxed), 0);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
        assert_eq!(err.kind, ErrorKind::Library);
        assert!(err.message.contains("No matching library"));
    }
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.eval("(import (rnrs base (6))) (+ 40 2)").unwrap().values,
        ["42"]
    );
}

#[test]
fn native_binding_storage_failure_discards_compilation_and_vm_can_retry() {
    const TEST: &str = "native_binding_storage_failure_discards_compilation_and_vm_can_retry";
    const CHILD: &str = "PARROT_SCHEME_NATIVE_BINDING_STORAGE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            TEST,
            CHILD,
            &[
                "slot",
                "frozen-text",
                "frozen-node",
                "frozen-table",
                "version",
                "declaration",
                "exports",
            ],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    let function = NativeFunction::new(0, 0, |ctx, _| Ok(vec![ctx.integer(42)?])).unwrap();
    let mut vm = Vm::default();
    let library = NativeLibrary::new(
        "host",
        vec![6; 13],
        BTreeMap::from([("answer".into(), function)]),
    )
    .unwrap();
    vm.add_native_library(library).unwrap();
    let program = "(import (host)) (answer)";
    let mut input = vm.prepare_named("n.ss", program).unwrap();
    assert!(
        input
            .read_slice(std::num::NonZeroUsize::MAX)
            .unwrap()
            .is_ready()
    );
    limit_injection_to_current_thread();
    let slot_size = "\0native:0".len();
    let version_size = 13 * size_of::<num_bigint::BigInt>();
    let version_align = align_of::<num_bigint::BigInt>();
    // 标记之后的序号从 1 开始。槽名之后依次复制名称、分配节点及共享表。
    // 版本向量之后依次预留库表、分配声明和共享导出表。
    let (size, alignment, skip, ordinal, diagnostic) = match kind {
        "slot" => (slot_size, 1, 0, 0, "Cannot allocate native binding slot"),
        "frozen-text" => (
            slot_size,
            1,
            1,
            0,
            "Syntax identifier text allocation failed",
        ),
        "frozen-node" => (slot_size, 1, 0, 2, "Cannot allocate binding node"),
        "frozen-table" => (slot_size, 1, 0, 3, "Cannot share frozen bindings"),
        "version" => (
            version_size,
            version_align,
            0,
            0,
            "Cannot retain native library version",
        ),
        "declaration" => (
            version_size,
            version_align,
            0,
            2,
            "Cannot share library declaration",
        ),
        "exports" => (
            version_size,
            version_align,
            0,
            3,
            "Cannot share library exports",
        ),
        _ => unreachable!(),
    };
    if ordinal == 0 {
        EXACT_BYTES.store(size, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(alignment, Ordering::Relaxed);
        SKIP_EXACT_MATCHES.store(skip, Ordering::Relaxed);
    } else {
        PRELUDE_BYTES.store(size, Ordering::Relaxed);
        PRELUDE_ALIGNMENT.store(alignment, Ordering::Relaxed);
        PRELUDE_REMAINING.store(1, Ordering::Relaxed);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let result = input.start();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    if ordinal == 0 {
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), size);
    } else {
        assert_eq!(PRELUDE_REMAINING.load(Ordering::Relaxed), 0);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), ordinal);
        assert_ne!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    }
    check_diagnostic(&error, Some(diagnostic));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval(program).unwrap().values, ["42"]);
}

#[test]
fn compiler_input_copy_rejects_payload_allocation_and_retries() {
    const TEST: &str = "compiler_input_copy_rejects_payload_allocation_and_retries";
    const CHILD: &str = "PARROT_SCHEME_COMPILER_INPUT_COPY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            TEST,
            CHILD,
            &["program", "program-syntax", "library", "library-syntax"],
        );
        return;
    };
    let kind = allocation_mode(&mode);
    const SIZE: usize = 16_391;
    let text = "p".repeat(SIZE);
    let value = format!("(if #t 42 \"{text}\")");
    let program = if kind.starts_with("library") {
        format!("(library (hold) (export x) (import (rnrs)) (define x {value})) (import (hold)) x")
    } else {
        value
    };
    let mut vm = Vm::default();
    let mut input = vm.prepare_named("copy.ss", &program).unwrap();
    assert!(
        input
            .read_slice(std::num::NonZeroUsize::MAX)
            .unwrap()
            .is_ready()
    );
    limit_injection_to_current_thread();
    EXACT_BYTES.store(SIZE, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(usize::from(kind.ends_with("syntax")), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = input.start();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), SIZE);
    check_diagnostic(&error, Some("Reader location value allocation failed"));
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval(&program).unwrap().values, ["42"]);
}

#[test]
fn compiler_identifier_allocation_failures_preserve_the_vm() {
    const TEST: &str = "compiler_identifier_allocation_failures_preserve_the_vm";
    const CHILD: &str = "PARROT_SCHEME_LAMBDA_FORMAL_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["formal", "syntax", "pair", "macro"]);
        return;
    };
    let kind = allocation_mode(&mode);
    limit_injection_to_current_thread();
    const BYTES: usize = 4099;
    let formal = "x".repeat(BYTES);
    let program = match kind {
        "formal" => format!("((lambda ({formal}) (+ {formal} 1)) saved)"),
        "syntax" => format!("(if (identifier? #'{formal}) (+ saved 1) 0)"),
        "pair" => format!("(if (pair? (syntax->datum #'(a . {formal}))) (+ saved 1) 0)"),
        "macro" => format!(
            "(let-syntax ((m (syntax-rules () ((_) #'{formal})))) (if (identifier? (m)) (+ saved 1) 0))"
        ),
        _ => unreachable!(),
    };
    EXACT_BYTES.store(BYTES, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);

    // 在相同初始状态下逐次拒绝一次匹配申请，直到整次编译不再触发故障。
    for skip in 0.. {
        let mut vm = Vm::default();
        vm.eval("(define saved 41)").unwrap();
        let mut input = vm.prepare_named("formal.ss", &program).unwrap();
        assert!(
            input
                .read_slice(std::num::NonZeroUsize::MAX)
                .unwrap()
                .is_ready()
        );
        FAILED_BYTES.store(0, Ordering::Relaxed);
        SKIP_EXACT_MATCHES.store(skip, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = input.start();
        ACTIVE.store(false, Ordering::Relaxed);
        let denied = FAILED_BYTES.load(Ordering::Relaxed);
        if denied == 0 {
            result.unwrap();
            assert!(skip > 0);
            loop {
                match vm.run_slice(4096).unwrap() {
                    parrot_scheme_rust::RunState::Complete(value) => {
                        assert_eq!(value.values, ["42"]);
                        return;
                    }
                    parrot_scheme_rust::RunState::Yielded => {}
                    #[cfg(feature = "std")]
                    parrot_scheme_rust::RunState::Waiting { .. } => {
                        panic!("unexpected wait while evaluating a pure expression")
                    }
                }
            }
        }
        assert_eq!(denied, BYTES);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
        assert_eq!(vm.eval(&program).unwrap().values, ["42"]);
    }
}

#[test]
fn installed_pattern_name_copy_recovers_in_the_same_vm() {
    const TEST: &str = "installed_pattern_name_copy_recovers_in_the_same_vm";
    const CHILD: &str = "PARROT_SCHEME_INSTALLED_PATTERN";
    let Ok(_mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["pattern"]);
        return;
    };
    const SIZE: usize = 4099;
    let name = "x".repeat(SIZE);
    let source = format!("(syntax-case input () (({name}) (+ saved 1)))");
    limit_injection_to_current_thread();
    EXACT_BYTES.store(SIZE, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    for index in 0.. {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define saved 41) (define input #'(item))")
            .unwrap();
        vm.start(&source).unwrap();
        FAILED_BYTES.store(0, Ordering::Relaxed);
        SKIP_EXACT_MATCHES.store(index, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = loop {
            match vm.run_slice(4096) {
                Ok(parrot_scheme_rust::RunState::Yielded) => continue,
                other => break other,
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        if FAILED_BYTES.load(Ordering::Relaxed) == 0 {
            assert!(index > 0);
            let parrot_scheme_rust::RunState::Complete(value) = result.unwrap() else {
                panic!("pattern execution suspended");
            };
            assert_eq!(value.values, ["42"]);
            return;
        }
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("saved").unwrap().values, ["41"]);
        assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
    }
}

#[test]
fn syntax_case_child_allocation_failures_preserve_the_vm() {
    const TEST: &str = "syntax_case_child_allocation_failures_preserve_the_vm";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_CHILD_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["list", "vector", "remainder"]);
        return;
    };
    const BYTES: usize = 4099;
    let name = "x".repeat(BYTES);
    let (input, program) = match allocation_mode(&mode) {
        "list" => (
            format!("#'({name})"),
            "(syntax-case input () ((head) (if (identifier? #'head) (+ saved 1) 0)))",
        ),
        "vector" => (
            format!("#'#({name})"),
            "(syntax-case input () (#(head) (if (identifier? #'head) (+ saved 1) 0)))",
        ),
        "remainder" => (
            format!("#'(a {name})"),
            "(syntax-case input () ((a . rest) (if (pair? (syntax->datum #'rest)) (+ saved 1) 0)))",
        ),
        _ => unreachable!(),
    };
    limit_injection_to_current_thread();
    EXACT_BYTES.store(BYTES, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    for skip in 0.. {
        let mut vm = Vm::default();
        vm.eval("(define saved 41)").unwrap();
        vm.eval(&format!("(define input {input})")).unwrap();
        vm.start(program).unwrap();
        FAILED_BYTES.store(0, Ordering::Relaxed);
        SKIP_EXACT_MATCHES.store(skip, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = loop {
            match vm.run_slice(4096) {
                Ok(parrot_scheme_rust::RunState::Yielded) => continue,
                result => break result,
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        let denied = FAILED_BYTES.load(Ordering::Relaxed);
        if denied == 0 {
            assert!(skip > 0);
            let parrot_scheme_rust::RunState::Complete(value) = outcome.unwrap() else {
                panic!("unexpected wait in syntax-case");
            };
            assert_eq!(value.values, ["42"]);
            return;
        }
        assert_eq!(denied, BYTES);
        assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
        assert_eq!(vm.eval(program).unwrap().values, ["42"]);
    }
}

#[test]
fn syntax_vector_cursor_recovers_when_word_sized_workspace_is_denied() {
    const NAME: &str = "syntax_vector_cursor_recovers_when_word_sized_workspace_is_denied";
    const CHILD: &str = "PARROT_SCHEME_VECTOR_CURSOR_ALLOCATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["empty", "syntax", "datum"]);
        return;
    };
    let (source, pattern) = match allocation_mode(&mode) {
        "empty" => ("#'#()", "#()"),
        "syntax" => ("#'#(x)", "#(_)"),
        "datum" => ("(vector 'x)", "#(_)"),
        _ => unreachable!(),
    };
    let setup = format!("(define saved 41) (define input {source})");
    let program = format!("(syntax-case input () ({pattern} (+ saved 1)))");
    // 原游标为两个引用计数和一个 Vec 分配五个机器字。逐个拒绝同形申请。
    let size = size_of::<[usize; 5]>();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(size, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<usize>(), Ordering::Relaxed);
    for ordinal in 0.. {
        let mut vm = Vm::default();
        vm.eval(&setup).unwrap();
        vm.start(&program).unwrap();
        SKIP_EXACT_MATCHES.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = loop {
            match vm.run_slice(4096) {
                Ok(parrot_scheme_rust::RunState::Yielded) => continue,
                other => break other,
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        if FAILED_BYTES.load(Ordering::Relaxed) == 0 {
            let parrot_scheme_rust::RunState::Complete(output) = result.unwrap() else {
                panic!("unexpected pending vector pattern");
            };
            assert_eq!(output.values, ["42"]);
            break;
        }
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("(+ saved 1)").unwrap().values, ["42"]);
        assert_eq!(vm.eval(&program).unwrap().values, ["42"]);
    }
}

#[test]
fn syntax_case_recovers_at_each_capture_and_render_allocation() {
    const TEST: &str = "syntax_case_recovers_at_each_capture_and_render_allocation";
    const CHILD: &str = "PARROT_SCHEME_CAPTURE_TABLE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["single", "many", "render"]);
        return;
    };
    let (op, input, program, check) = match allocation_mode(&mode) {
        "single" => (
            "%syntax-match",
            "'(11 22)",
            "(set! saved (syntax-case input () ((z a) (list #'a #'z))))",
            "(equal? saved '(22 11))",
        ),
        "many" => (
            "%syntax-match",
            "'((11 22) (33 44) 42)",
            "(set! saved (syntax-case input () (((z a) ... end) (list #'(a ...) #'(z ...) #'end))))",
            "(equal? saved '((22 44) (11 33) 42))",
        ),
        "render" => (
            "%syntax-render",
            "'((11 22) (33 44))",
            "(set! saved (syntax-case input () (((z a) ...) #'((a z) ...))))",
            "(equal? saved '((22 11) (44 33)))",
        ),
        _ => unreachable!(),
    };
    limit_injection_to_current_thread();
    let setup = format!("(define input {input}) (define saved 'old)");
    check_call_recovery(op, &setup, program, "(eq? saved 'old)", check);
}

#[test]
fn syntax_violation_recovers_at_each_condition_allocation() {
    const TEST: &str = "syntax_violation_recovers_at_each_condition_allocation";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_CONDITION_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["anonymous", "explicit", "inferred"]);
        return;
    };
    limit_injection_to_current_thread();
    let (form, args, who, subform) = match allocation_mode(&mode) {
        "anonymous" => (
            "(vector 1)",
            "#f msg form",
            "(not (who-condition? saved))",
            "#f",
        ),
        "explicit" => (
            "(vector 1)",
            "'caller msg form detail",
            "(eq? (condition-who saved) 'caller)",
            "detail",
        ),
        "inferred" => (
            "#'(head 9)",
            "#f msg form detail",
            "(eq? (condition-who saved) 'head)",
            "detail",
        ),
        _ => unreachable!(),
    };
    let setup = format!(
        "(define saved 'old) (define form {form}) (define detail (vector 2)) (define msg (string-copy \"issue\"))"
    );
    let program = format!("(set! saved (guard (c (else c)) (syntax-violation {args})))");
    let expected = format!(
        "(and (syntax-violation? saved) {who} (string=? (condition-message saved) msg) (eq? (syntax-violation-form saved) form) (eq? (syntax-violation-subform saved) {subform}))"
    );
    check_call_recovery(
        "syntax-violation",
        &setup,
        &program,
        "(eq? saved 'old)",
        &expected,
    );
}

#[test]
fn simple_conditions_recovers_from_allocations_after_yielding() {
    const TEST: &str = "simple_conditions_recovers_from_allocations_after_yielding";
    const CHILD: &str = "PARROT_SCHEME_CONDITION_LIST_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["resumed"]);
        return;
    };
    limit_injection_to_current_thread();
    assert_eq!(allocation_mode(&mode), "resumed");
    let resumed = check_call_recovery(
        "simple-conditions",
        "(define part (make-warning)) (define saved 'old)
         (define (repeat c n) (if (= n 0) c (repeat (condition c c) (- n 1))))
         (define input (repeat part 10))",
        "(set! saved (simple-conditions input))",
        "(eq? saved 'old)",
        "(and (= (length saved) 1024) (eq? (list-ref saved 1023) part))",
    );
    assert!(resumed > 0);
}

#[test]
fn invalid_condition_accessor_recovers_at_each_allocation() {
    const TEST: &str = "invalid_condition_accessor_recovers_at_each_allocation";
    const CHILD: &str = "PARROT_SCHEME_INVALID_ACCESSOR_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["immediate", "heap"]);
        return;
    };
    let bad = match allocation_mode(&mode) {
        "immediate" => "#f",
        "heap" => "(vector 7)",
        _ => unreachable!(),
    };
    limit_injection_to_current_thread();
    check_call_recovery(
        "condition-accessor",
        &format!("(define saved 'old) (define bad {bad})"),
        "(set! saved (guard (c (else c)) (condition-accessor (record-type-descriptor &warning) bad)))",
        "(eq? saved 'old)",
        "(and (assertion-violation? saved)
              (eq? (condition-who saved) 'condition-accessor)
              (string=? (condition-message saved) \"Expected procedure\")
              (eq? (car (condition-irritants saved)) bad)
              (null? (cdr (condition-irritants saved))))",
    );
}

#[test]
fn binding_compilation_recovers_after_temporary_storage_is_denied() {
    const NAME: &str = "binding_compilation_recovers_after_temporary_storage_is_denied";
    const CHILD: &str = "PARROT_SCHEME_BINDING_STORAGE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "initializers",
                "recursive-names",
                "sequential-functions",
                "parallel-params",
                "parallel-scope",
                "named-params",
                "named-scope",
                "lambda-params",
                "rest-scope",
            ],
        );
        return;
    };
    const COUNT: usize = 17;
    let (form, bytes, skip, diagnostic) = match allocation_mode(&mode) {
        "initializers" => (
            "letrec*",
            COUNT * size_of::<(&str, &Datum)>(),
            0,
            "Cannot retain binding initializers",
        ),
        // On this ABI the names and initializer arrays request the same size.
        "recursive-names" => (
            "letrec",
            COUNT * size_of::<String>(),
            usize::from(size_of::<String>() == size_of::<(&str, &Datum)>()),
            "Cannot retain recursive binding names",
        ),
        "sequential-functions" => (
            "let*",
            COUNT * size_of::<usize>(),
            0,
            "Cannot retain sequential binding functions",
        ),
        "parallel-params" => (
            "let",
            COUNT * size_of::<String>(),
            0,
            "Cannot retain let parameters",
        ),
        "named-params" => (
            "let loop",
            COUNT * size_of::<String>(),
            0,
            "Cannot retain let parameters",
        ),
        "parallel-scope" => (
            "let",
            COUNT * size_of::<String>(),
            1,
            "Cannot retain closure scope names",
        ),
        "named-scope" => (
            "let loop",
            COUNT * size_of::<String>(),
            1,
            "Cannot retain closure scope names",
        ),
        "lambda-params" => (
            "lambda",
            COUNT * size_of::<String>(),
            0,
            "Cannot retain closure parameters",
        ),
        "rest-scope" => (
            "lambda-rest",
            COUNT * size_of::<String>(),
            0,
            "Cannot retain closure scope names",
        ),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(import (rnrs)) (define kept 40) (define-record-type (point make-point point?) (fields (immutable x point-x)))").unwrap();
    let mut bindings = String::new();
    for i in 0..COUNT {
        use std::fmt::Write;
        write!(bindings, "(v{i} 2) ").unwrap();
    }
    let source = if form.starts_with("lambda") {
        // Give the rest slot a distinct table size from the fixed parameters.
        let first = usize::from(form == "lambda-rest");
        let params = (first..COUNT)
            .map(|i| format!("v{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let values = vec!["2"; COUNT].join(" ");
        format!("((lambda ({params} . rest) (+ kept v16)) {values})")
    } else {
        format!("({form} ({bindings}) (+ kept v16))")
    };
    limit_injection_to_current_thread();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    SKIP_EXACT_MATCHES.store(skip, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.eval(&source);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some(diagnostic));
    assert_eq!(vm.eval("kept").unwrap().values, ["40"]);
    assert_eq!(vm.eval("(point-x (make-point 42))").unwrap().values, ["42"]);
    assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
}

#[test]
fn lexical_scope_page_denial_does_not_publish_partial_definitions() {
    const CHILD: &str = "PARROT_SCHEME_LEXICAL_PAGE";
    const TEST: &str = "lexical_scope_page_denial_does_not_publish_partial_definitions";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["page"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "page");
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(import (rnrs)) (define keep 40) (define-record-type (p make-p p?) (fields (immutable x px)))").unwrap();
    let mut bindings = String::new();
    for i in 0..17 {
        use std::fmt::Write;
        write!(bindings, "(v{i} 2) ").unwrap();
    }
    let source = format!("(let ({bindings}) (+ keep v16))");
    let first_page = 17 * size_of::<(String, String)>();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(first_page, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.eval(&source);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), first_page);
    let error = result.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    check_diagnostic(&error, Some("Cannot grow lexical binding table"));
    assert_eq!(vm.eval("(px (make-p keep))").unwrap().values, ["40"]);
    assert_eq!(vm.eval(&source).unwrap().values, ["42"]);
}

#[test]
fn transcoding_uses_borrowed_input_and_recovers_from_output_growth_failure() {
    const NAME: &str = "transcoding_uses_borrowed_input_and_recovers_from_output_growth_failure";
    const CHILD: &str = "PARROT_SCHEME_CODEC_STORAGE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &[
                "encode-input",
                "decode-input",
                "encode-output",
                "decode-output",
            ],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    let decode = mode.starts_with("decode");
    let input = mode.ends_with("input");
    let mut vm = Vm::default();
    vm.eval(r"(define s (make-string 4099 #\a)) (define b (make-bytevector 4099 97)) (define tx (make-transcoder (utf-8-codec) 'none 'raise))").unwrap();
    let expression = if decode {
        "(string-length (bytevector->string b tx))"
    } else {
        "(bytevector-length (string->bytevector s tx))"
    };
    let request = if input {
        4099 * size_of::<char>()
    } else if decode {
        4096 * size_of::<char>()
    } else {
        4096
    };
    limit_injection_to_current_thread();
    EXACT_BYTES.store(request, Ordering::Relaxed);
    vm.start(expression).unwrap();
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            result => break result,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    if input {
        let parrot_scheme_rust::RunState::Complete(value) = result.unwrap() else {
            panic!("incomplete conversion")
        };
        assert_eq!(value.values, ["4099"]);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    } else {
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), request);
        check_diagnostic(
            &error,
            Some(if decode {
                "Decoded string allocation failed"
            } else {
                "Encoded bytevector allocation failed"
            }),
        );
    }
    assert_eq!(
        vm.eval("(list (char->integer (string-ref s 4098)) (bytevector-u8-ref b 4098))")
            .unwrap()
            .values,
        ["(97 97)"]
    );
    assert_eq!(vm.eval(expression).unwrap().values, ["4099"]);
}

#[test]
fn scalar_port_reads_and_position_queries_use_existing_storage() {
    const TEST: &str = "scalar_port_reads_and_position_queries_use_existing_storage";
    const CHILD: &str = "PARROT_SCHEME_PORT_CURSOR_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["text", "binary"]);
        return;
    };
    const UNITS: usize = 8209;
    let mut vm = Vm::default();
    let (create, read, peek) = match allocation_mode(&mode) {
        "text" => (
            r"(open-string-input-port (make-string 8209 #\x))",
            "(char->integer (read-char p))",
            "(char->integer (peek-char p))",
        ),
        "binary" => (
            "(open-bytevector-input-port (make-bytevector 8209 120))",
            "(get-u8 p)",
            "(lookahead-u8 p)",
        ),
        _ => unreachable!(),
    };
    vm.eval(&format!("(define p {create})")).unwrap();
    let source = format!(
        "(begin (set-port-position! p 8207)
          (let* ((a {peek}) (first {read}) (middle (port-position p)) (last {read})
                 (eof (port-eof? p)))
            (list a first middle last eof (port-position p)
                  (port-has-port-position? p) (port-has-set-port-position!? p) (port-transcoder p))))"
    );
    vm.start(&source).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(UNITS * size_of::<u32>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            value => break value,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), 0);
    let parrot_scheme_rust::RunState::Complete(output) = result.unwrap() else {
        panic!("incomplete port read")
    };
    assert_eq!(output.values, ["(120 120 8208 120 #t 8209 #t #t #f)"]);
    assert_eq!(vm.eval("(port-position p)").unwrap().values, ["8209"]);
}

#[test]
fn output_port_copy_failure_precedes_callback_and_host_output() {
    const TEST: &str = "output_port_copy_failure_precedes_callback_and_host_output";
    const CHILD: &str = "PARROT_SCHEME_PORT_OUTPUT_COPY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["utf16", "host"]);
        return;
    };
    let utf16 = allocation_mode(&mode) == "utf16";
    let mut vm = Vm::default();
    let (expression, bytes) = if utf16 {
        vm.eval(
            r#"
            (define received '())
            (define destination
              (transcoded-port
                (make-custom-binary-output-port "sink"
                  (lambda (b i n)
                    (set! received (cons (bytevector-u8-ref b i) received))
                    n)
                  #f #f #f)
                (make-transcoder (utf-16-codec) 'none 'raise)))
            (define supplementary (integer->char 65536))
        "#,
        )
        .unwrap();
        ("(put-char destination supplementary)", 6)
    } else {
        vm.eval(
            "(define destination (standard-output-port))
                 (define payload (make-bytevector 4129 120))",
        )
        .unwrap();
        ("(put-bytevector destination payload)", 4129)
    };
    vm.start(expression).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(bytes, Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            result => break result,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(FAILED_BYTES.load(Ordering::Relaxed), bytes);
    assert!(vm.captured_output().is_empty());
    if utf16 {
        assert_eq!(vm.eval("received").unwrap().values, ["()"]);
    }
    vm.try_collect_garbage().unwrap();
    let retry = vm.eval(expression).unwrap();
    if utf16 {
        assert_eq!(
            vm.eval("(reverse received)").unwrap().values,
            ["(254 255 216 0 220 0)"]
        );
    } else {
        assert_eq!(retry.output, "x".repeat(bytes));
    }
}

#[test]
fn failed_decoded_port_checkpoint_preserves_the_backing_input() {
    const NAME: &str = "failed_decoded_port_checkpoint_preserves_the_backing_input";
    const CHILD: &str = "PARROT_SCHEME_DECODED_CHECKPOINT";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["memory"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "memory");
    let mut vm = Vm::default();
    vm.eval(
        "(define p (open-bytevector-input-port (make-bytevector 4103 120)
                  (make-transcoder (utf-8-codec) 'none 'raise)))",
    )
    .unwrap();
    let request = "(string-length (get-string-n p 4099))";
    vm.start(request).unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(4099 * size_of::<u32>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            result => break result,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(
        FAILED_BYTES.load(Ordering::Relaxed),
        4099 * size_of::<u32>()
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval(request).unwrap().values, ["4099"]);
    assert_eq!(vm.eval("(get-string-all p)").unwrap().values, [r#""xxxx""#]);
}

#[test]
fn host_input_replays_bytes_and_temporary_eof_after_refill_failure() {
    use parrot_scheme_rust::{HostIo, HostIoResult, HostStream};
    use std::sync::Arc;
    const NAME: &str = "host_input_replays_bytes_and_temporary_eof_after_refill_failure";
    const CHILD: &str = "PARROT_SCHEME_HOST_INPUT_REPLAY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["binary", "text", "replacement"]);
        return;
    };
    let site = allocation_mode(&mode);
    struct Input {
        calls: AtomicUsize,
        first: u8,
    }
    impl HostIo for Input {
        fn read(&self, out: &mut [u8]) -> HostIoResult<usize> {
            let at = self.calls.fetch_add(1, Ordering::Relaxed);
            if at == 4099 || at > 4100 {
                return Ok(0);
            }
            out[0] = if at == 4100 {
                b'!'
            } else {
                self.first + (at % 7) as u8
            };
            Ok(1)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, _: HostStream) -> HostIoResult<()> {
            Ok(())
        }
    }
    let host = Arc::new(Input {
        calls: AtomicUsize::new(0),
        first: b'a',
    });
    let mut vm = Vm::default();
    vm.set_host_io(Some(host.clone())).unwrap();
    let binary = site != "text";
    vm.eval(if binary {
        "(define p (standard-input-port))"
    } else {
        "(define p (current-input-port))"
    })
    .unwrap();
    vm.start(if binary {
        "(get-bytevector-n p 4100)"
    } else {
        "(get-string-n p 4100)"
    })
    .unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(4099 * size_of::<u32>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<u32>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => continue,
            result => break result,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(
        FAILED_BYTES.load(Ordering::Relaxed),
        4099 * size_of::<u32>()
    );
    assert_eq!(host.calls.load(Ordering::Relaxed), 4100);
    vm.try_collect_garbage().unwrap();
    if site == "replacement" {
        let next = Arc::new(Input {
            calls: AtomicUsize::new(0),
            first: b'A',
        });
        vm.set_host_io(Some(next.clone())).unwrap();
        assert_eq!(vm.eval("(get-u8 p)").unwrap().values, ["65"]);
        assert_eq!(next.calls.load(Ordering::Relaxed), 1);
        return;
    }
    vm.set_host_io(Some(host.clone())).unwrap();
    if binary {
        assert_eq!(
            vm.eval("(get-bytevector-n p 3)").unwrap().values,
            ["#vu8(97 98 99)"]
        );
    } else {
        assert_eq!(vm.eval("(get-string-n p 3)").unwrap().values, [r#""abc""#]);
    }
    let rest = vm
        .eval(if binary {
            "(utf8->string (get-bytevector-n p 4097))"
        } else {
            "(get-string-n p 4097)"
        })
        .unwrap();
    let expected: String = (3..4099)
        .map(|i| char::from(b'a' + (i % 7) as u8))
        .collect();
    assert_eq!(rest.values, [format!("{expected:?}")]);
    assert_eq!(host.calls.load(Ordering::Relaxed), 4100);
    // 上次批量读取已交付暂时 EOF 前的末段，下一次读取才能向宿主再取一个字节。
    assert_eq!(
        vm.eval(if binary {
            "(get-u8 p)"
        } else {
            "(char->integer (get-char p))"
        })
        .unwrap()
        .values,
        ["33"]
    );
    assert_eq!(host.calls.load(Ordering::Relaxed), 4101);
}

#[test]
fn ignored_bytes_and_partial_utf8_survive_host_read_error_between_checkpoints() {
    use parrot_scheme_rust::{HostIo, HostIoResult, HostStream};
    use std::sync::Arc;
    struct Interrupted(AtomicUsize);
    impl HostIo for Interrupted {
        fn read(&self, out: &mut [u8]) -> HostIoResult<usize> {
            let n = self.0.fetch_add(1, Ordering::Relaxed);
            out[0] = match n {
                0 => b'A',
                1..=10000 => 255,
                10001 => 0xf0,
                10002 => 0x9f,
                10003 => return Err(std::io::Error::other("input interrupted").into()),
                10004 => 0xa6,
                10005 => 0x80,
                10006 => b'Z',
                _ => return Ok(0),
            };
            Ok(1)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, _: HostStream) -> HostIoResult<()> {
            Ok(())
        }
    }
    let host = Arc::new(Interrupted(AtomicUsize::new(0)));
    let mut vm = Vm::default();
    vm.set_host_io(Some(host.clone())).unwrap();
    vm.eval(
        "(define p (transcoded-port (standard-input-port)
                (make-transcoder (utf-8-codec) 'none 'ignore)))",
    )
    .unwrap();
    assert_eq!(
        vm.eval("(get-string-n p 2)").unwrap_err().kind,
        ErrorKind::Io
    );
    assert_eq!(host.0.load(Ordering::Relaxed), 10004);
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(get-string-n p 2)").unwrap().values, [r#""A🦀""#]);
    assert_eq!(host.0.load(Ordering::Relaxed), 10006);
    assert_eq!(vm.eval("(get-string-all p)").unwrap().values, [r#""Z""#]);
}

#[test]
fn memory_line_result_allocation_failure_preserves_the_cursor() {
    const NAME: &str = "memory_line_result_allocation_failure_preserves_the_cursor";
    const CHILD: &str = "PARROT_SCHEME_MEMORY_LINE_RESULT";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["result"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "result");
    let mut vm = Vm::default();
    vm.eval(
        r#"(define p (open-string-input-port (string-append (make-string 4099 #\λ) "\nlast")))"#,
    )
    .unwrap();
    vm.start("(string-length (get-line p))").unwrap();
    limit_injection_to_current_thread();
    EXACT_BYTES.store(4099 * size_of::<char>(), Ordering::Relaxed);
    PAYLOAD_ALIGNMENT.store(align_of::<char>(), Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = loop {
        match vm.run_slice(64) {
            Ok(parrot_scheme_rust::RunState::Yielded) => (),
            result => break result,
        }
    };
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    assert_eq!(
        FAILED_BYTES.load(Ordering::Relaxed),
        4099 * size_of::<char>()
    );
    vm.try_collect_garbage().unwrap();
    assert_eq!(vm.eval("(list (port-position p) (string-length (get-line p)) (get-line p) (eof-object? (get-line p)))").unwrap().values,[r#"(0 4099 "last" #t)"#]);
}

#[test]
fn interaction_input_allocation_failures_preserve_prefix_and_vm() {
    use parrot_scheme_rust::{Cancellation, HostIo, HostIoResult, HostStream};
    use std::sync::Arc;
    const NAME: &str = "interaction_input_allocation_failures_preserve_prefix_and_vm";
    const CHILD: &str = "PARROT_SCHEME_INTERACTION_INPUT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["token", "buffer"]);
        return;
    };
    limit_injection_to_current_thread();
    let kind = allocation_mode(&mode);
    struct Input {
        data: Vec<u8>,
        position: AtomicUsize,
    }
    impl HostIo for Input {
        fn read(&self, output: &mut [u8]) -> HostIoResult<usize> {
            let index = self.position.load(Ordering::Relaxed);
            if index == self.data.len() {
                return Ok(0);
            }
            output[0] = self.data[index];
            self.position.store(index + 1, Ordering::Relaxed);
            Ok(1)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, _: HostStream) -> HostIoResult<()> {
            Ok(())
        }
    }
    let text = "x".repeat(700);
    let input = Arc::new(Input {
        data: format!("{text}\n次行\n").into_bytes(),
        position: AtomicUsize::new(0),
    });
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.set_host_io(Some(input.clone())).unwrap();
    let cancellation = Cancellation::try_new().unwrap();
    vm.set_cancellation(cancellation.clone()).unwrap();
    cancellation.cancel();
    if kind == "token" {
        THRESHOLD.store(1, Ordering::Relaxed);
    } else {
        EXACT_BYTES.store(512, Ordering::Relaxed);
        PAYLOAD_ALIGNMENT.store(1, Ordering::Relaxed);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.interaction_read_line();
    ACTIVE.store(false, Ordering::Relaxed);
    let error = result.expect_err("input allocation must be refused");
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    if kind == "token" {
        assert_eq!(input.position.load(Ordering::Relaxed), 0);
    } else {
        assert!(input.position.load(Ordering::Relaxed) >= 256);
    }
    assert!(cancellation.is_cancelled());
    vm.try_collect_garbage().unwrap();
    assert_eq!(
        vm.interaction_read_line().unwrap().as_deref(),
        Some(text.as_str())
    );
    assert_eq!(input.position.load(Ordering::Relaxed), text.len() + 1);
    assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("次行"));
    assert_eq!(vm.interaction_read_line().unwrap(), None);
    assert_eq!(input.position.load(Ordering::Relaxed), input.data.len());
    assert_eq!(vm.start("kept").unwrap_err().kind, ErrorKind::Cancelled);
    vm.set_cancellation(Cancellation::try_new().unwrap())
        .unwrap();
    assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
}

#[test]
fn interaction_input_recovers_at_every_allocation_and_keeps_unicode_scalars() {
    use parrot_scheme_rust::{HostIo, HostIoResult, HostStream};
    use std::sync::Arc;
    const NAME: &str = "interaction_input_recovers_at_every_allocation_and_keeps_unicode_scalars";
    const CHILD: &str = "PARROT_SCHEME_INTERACTION_ORDINAL_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["all"]);
        return;
    };
    assert_eq!(allocation_mode(&mode), "all");
    limit_injection_to_current_thread();
    const LINE: &str = "ab😀çab😀çab😀ç";
    struct Input(AtomicUsize);
    impl HostIo for Input {
        fn read(&self, out: &mut [u8]) -> HostIoResult<usize> {
            let bytes = concat!("ab😀çab😀çab😀ç", "\nnext\n").as_bytes();
            let index = self.0.load(Ordering::Relaxed);
            if index == bytes.len() {
                return Ok(0);
            }
            out[0] = bytes[index];
            self.0.store(index + 1, Ordering::Relaxed);
            Ok(1)
        }
        fn write(&self, _: HostStream, _: &[u8]) -> HostIoResult<()> {
            Ok(())
        }
        fn flush(&self, _: HostStream) -> HostIoResult<()> {
            Ok(())
        }
    }
    fn setup() -> (Vm, Arc<Input>) {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42)").unwrap();
        let input = Arc::new(Input(AtomicUsize::new(0)));
        vm.set_host_io(Some(input.clone())).unwrap();
        (vm, input)
    }
    let (mut vm, _) = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibration = vm.interaction_read_line();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(calibration.unwrap().as_deref(), Some(LINE));
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((10..1024).contains(&total));
    for ordinal in 1..=total {
        let (mut vm, input) = setup();
        let instructions = vm.statistics().instructions;
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.interaction_read_line();
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(
            FAILED_BYTES.load(Ordering::Relaxed) > 0,
            "ordinal {ordinal}"
        );
        assert_eq!(
            result.unwrap_err().kind,
            ErrorKind::Resource,
            "ordinal {ordinal}"
        );
        assert_eq!(vm.statistics().instructions, instructions);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        assert_eq!(
            vm.interaction_read_line().unwrap().as_deref(),
            Some(LINE),
            "ordinal {ordinal}"
        );
        assert_eq!(input.0.load(Ordering::Relaxed), LINE.len() + 1);
        assert_eq!(vm.interaction_read_line().unwrap().as_deref(), Some("next"));
        assert_eq!(vm.interaction_read_line().unwrap(), None);
    }
}

#[test]
fn deferred_gc_retries_every_allocation_without_losing_error_roots() {
    use core::num::NonZeroUsize;
    const NAME: &str = "deferred_gc_retries_every_allocation_without_losing_error_roots";
    const CHILD: &str = "PARROT_SCHEME_DEFERRED_GC_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["all", "submission"]);
        return;
    };
    limit_injection_to_current_thread();
    fn setup() -> Vm {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept (make-vector 1024 42))").unwrap();
        vm.eval("(let ((local (vector 9))) (error 'fault \"expected\"))")
            .unwrap_err();
        assert!(vm.has_deferred_collection());
        vm
    }
    fn drain(vm: &mut Vm) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100_000 {
            if vm.collect_garbage_slice(NonZeroUsize::MIN)?.is_ready() {
                return Ok(());
            }
        }
        panic!("deferred collection stalled");
    }
    if allocation_mode(&mode) == "submission" {
        let mut vm = setup();
        let local = vm.inspect("local", 0).unwrap();
        let mut submission = vm
            .prepare_named("not-published.ss", "(define unpublished 7)")
            .unwrap();
        THRESHOLD.store(1, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let error = loop {
            match submission.read_slice(NonZeroUsize::MIN) {
                Err(error) => break error,
                Ok(state) => assert!(state.is_pending()),
            }
        };
        ACTIVE.store(false, Ordering::Relaxed);
        drop(submission);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(vm.has_deferred_collection());
        assert_eq!(vm.inspect("local", 0).unwrap(), local);
        drain(&mut vm).unwrap();
        assert_eq!(vm.eval("(vector-ref kept 1023)").unwrap().values, ["42"]);
        assert_eq!(vm.eval("unpublished").unwrap_err().kind, ErrorKind::Compile);
        return;
    }
    assert_eq!(allocation_mode(&mode), "all");
    let mut vm = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibrated = drain(&mut vm);
    ACTIVE.store(false, Ordering::Relaxed);
    calibrated.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..1024).contains(&total));
    for ordinal in 1..=total {
        let mut vm = setup();
        let instructions = vm.statistics().instructions;
        let local = vm.inspect("local", 0).unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut vm);
        ACTIVE.store(false, Ordering::Relaxed);
        assert!(
            FAILED_BYTES.load(Ordering::Relaxed) > 0,
            "ordinal {ordinal}"
        );
        assert_eq!(
            result.unwrap_err().kind,
            ErrorKind::Resource,
            "ordinal {ordinal}"
        );
        assert!(vm.has_deferred_collection());
        assert!(!vm.is_running());
        assert_eq!(vm.statistics().instructions, instructions);
        assert_eq!(vm.inspect("local", 0).unwrap(), local);
        drain(&mut vm).unwrap();
        assert!(!vm.has_deferred_collection());
        assert_eq!(vm.inspect("local", 0).unwrap(), local);
        assert_eq!(vm.eval("(vector-ref kept 1023)").unwrap().values, ["42"]);
    }
}

#[test]
fn continuation_retirement_allocator_refusal_can_resume_or_drop() {
    use core::num::NonZeroUsize;
    const NAME: &str = "continuation_retirement_allocator_refusal_can_resume_or_drop";
    const CHILD: &str = "PARROT_SCHEME_RETIREMENT_STACK_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    fn setup() -> Vm {
        let limits = parrot_scheme_rust::Limits {
            gc_interval: usize::MAX,
            ..Default::default()
        };
        let mut vm = Vm::new(limits).unwrap();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42) (define saved #f) (define (descend n) (if (= n 0) (call/cc (lambda (k) (set! saved k) 0)) (+ 1 (descend (- n 1))))) (descend 24)").unwrap();
        // Error returns before GC; the detached continuation is now garbage.
        vm.eval("(set! saved #f) (error 'expected \"retire\")")
            .unwrap_err();
        vm
    }
    fn drain(vm: &mut Vm) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100_000 {
            if vm.collect_garbage_slice(NonZeroUsize::MIN)?.is_ready() {
                return Ok(());
            }
        }
        panic!("retirement stalled");
    }
    let mut vm = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibration = drain(&mut vm);
    ACTIVE.store(false, Ordering::Relaxed);
    calibration.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..1024).contains(&total));
    let mut saw_retirement = false;
    for ordinal in 1..=total {
        let mut vm = setup();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut vm);
        if allocation_mode(&mode) == "drop" {
            // Keep the actual allocator refusal active during owner destruction.
            drop(vm);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(vm.has_deferred_collection());
            drain(&mut vm).unwrap();
            assert!(!vm.has_deferred_collection());
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource, "ordinal={ordinal}");
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        saw_retirement |= error.message == "Continuation retirement stack allocation failed";
    }
    if !persistent {
        assert!(
            saw_retirement,
            "retirement link allocation was not exercised"
        );
    }
}

#[test]
fn error_execution_retirement_survives_allocator_refusal_and_owner_drop() {
    use core::num::NonZeroUsize;
    const NAME: &str = "error_execution_retirement_survives_allocator_refusal_and_owner_drop";
    const CHILD: &str = "PARROT_SCHEME_ERROR_EXECUTION_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["handoff", "drop", "maintenance"]);
        return;
    };
    limit_injection_to_current_thread();
    fn running() -> Vm {
        let mut vm = Vm::default();
        vm.enable_interaction().unwrap();
        vm.eval("(define kept 42) (define (descend n) (+ 1 (descend (+ n 1))))")
            .unwrap();
        vm.start("(descend 0)").unwrap();
        for _ in 0..100_000 {
            vm.run_slice(1).unwrap();
            if vm.statistics().max_frames >= 32 {
                return vm;
            }
        }
        panic!("recursive frames did not accumulate");
    }
    fn failed() -> Vm {
        let mut vm = running();
        vm.cancel();
        assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        vm
    }
    fn drain(vm: &mut Vm) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100_000 {
            if vm.collect_garbage_slice(NonZeroUsize::MIN)?.is_ready() {
                return Ok(());
            }
        }
        panic!("execution retirement stalled");
    }
    if allocation_mode(&mode) != "maintenance" {
        let mut vm = running();
        vm.cancel();
        THRESHOLD.store(1, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.run_slice(1);
        if allocation_mode(&mode) == "drop" {
            drop(vm); // persistent refusal remains active during destruction
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(!vm.is_running() && vm.has_deferred_collection());
            drain(&mut vm).unwrap();
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        return;
    }
    let mut vm = failed();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = drain(&mut vm);
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..1024).contains(&total));
    let mut saw_retirement = false;
    for ordinal in 1..=total {
        let mut vm = failed();
        let local = vm.inspect("n", 0).unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut vm);
        ACTIVE.store(false, Ordering::Relaxed);
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(vm.has_deferred_collection());
        assert_eq!(vm.inspect("n", 0).unwrap(), local);
        saw_retirement |= error.message == "Continuation retirement stack allocation failed";
        drain(&mut vm).unwrap();
        assert_eq!(vm.inspect("n", 0).unwrap(), local);
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    if !mode.ends_with(":persistent") {
        assert!(saw_retirement);
    }
}

#[test]
fn native_retirement_cancellation_and_drop_survive_actual_allocator_refusal() {
    const NAME: &str = "native_retirement_cancellation_and_drop_survive_actual_allocator_refusal";
    const CHILD: &str = "PARROT_SCHEME_NATIVE_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["handoff", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define kept 42)").unwrap();
    vm.start("(make-vector 8192 'retirement)").unwrap();
    for _ in 0..20_000 {
        if vm.debug_event().procedure == "make-vector" {
            break;
        }
        vm.run_slice(1).unwrap();
    }
    assert_eq!(vm.debug_event().procedure, "make-vector");
    // Fill several native pages so cancellation owns a substantial payload.
    for _ in 0..8 {
        vm.run_slice(1).unwrap();
    }
    assert_eq!(vm.debug_event().procedure, "make-vector");
    vm.cancel();
    THRESHOLD.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = vm.run_slice(1);
    if allocation_mode(&mode) == "drop" {
        drop(vm);
        ACTIVE.store(false, Ordering::Relaxed);
    } else {
        // Native retirement itself requires no allocation. Later frame/GC
        // preparation may refuse; retain all remaining ownership and retry.
        for _ in 0..512 {
            if vm
                .collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .is_err()
            {
                break;
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
}

#[test]
fn list_restart_host_writes_and_cleanup_allocate_nothing_during_refusal_then_recover() {
    const NAME: &str =
        "list_restart_host_writes_and_cleanup_allocate_nothing_during_refusal_then_recover";
    const CHILD: &str = "PARROT_SCHEME_LIST_RESTART_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["copy", "append", "apply"]);
        return;
    };
    limit_injection_to_current_thread();
    let (name, expression, target) = match allocation_mode(&mode) {
        "copy" => ("list->vector", "(list->vector xs)", 96),
        "append" => ("append", "(append xs '())", 32),
        "apply" => ("apply", "(apply list 'fixed xs)", 32),
        _ => unreachable!(),
    };
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    vm.eval("(define xs (vector->list (make-vector 4096 'payload))) (define result 'old)")
        .unwrap();
    let head = vm.eval("xs").unwrap().objects.remove(0);
    let marker = vm.eval("'changed").unwrap().objects.remove(0);
    let nil = vm.eval("'()").unwrap().objects.remove(0);
    let same = vm.pair_car(&head).unwrap();
    // Prepare the pair-page edit entry before refusing allocations. Its
    // allocation belongs to host heap mutation, not native restart cleanup.
    vm.set_pair_car(&head, &same).unwrap();
    drop(same);
    vm.start(&format!("(set! result {expression})")).unwrap();
    let mut seen = 0;
    for _ in 0..20_000 {
        let before = vm.statistics().instructions;
        vm.run_slice(1).unwrap();
        if vm.statistics().instructions > before && vm.debug_event().procedure == name {
            seen += 1;
            if seen == target {
                break;
            }
        }
    }
    assert_eq!(seen, target);
    vm.try_collect_garbage().unwrap();
    let probe = Datum::Bytevector(vec![0; 4096]);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    THRESHOLD.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = (|| -> parrot_scheme_rust::Result<()> {
        vm.set_pair_car(&head, &marker)?;
        vm.set_pair_cdr(&head, &nil)?;
        vm.set_pair_car(&head, &marker)?;
        for _ in 0..8 {
            vm.run_slice(1)?;
        }
        Ok(())
    })();
    let cleanup_allocations = PRINT_ALLOCATION.load(Ordering::Relaxed);
    // Prove the allocator is armed with a real rejected request while the
    // same partially restarted operation remains owned by the VM.
    let rejected = vm.import_value(&probe, true);
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    assert_eq!(cleanup_allocations, 0);
    assert_eq!(rejected.unwrap_err().kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    assert!(vm.is_running());
    for _ in 0..20_000 {
        if let parrot_scheme_rust::RunState::Complete(_) = vm.run_slice(1).unwrap() {
            break;
        }
    }
    assert!(!vm.is_running());
    assert_eq!(
        vm.eval("result").unwrap().values,
        [match name {
            "list->vector" => "#(changed)",
            "append" => "(changed)",
            _ => "(fixed changed)",
        }]
    );
}

#[test]
fn debug_retirement_maintenance_cancel_and_drop_survive_allocator_refusal() {
    const NAME: &str = "debug_retirement_maintenance_cancel_and_drop_survive_allocator_refusal";
    const CHILD: &str = "PARROT_SCHEME_DEBUG_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "cancel", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.enable_interaction().unwrap();
    let mut source = String::from("(define kept 42)");
    for i in 0..1024 {
        source.push_str(&format!(" (define debug-global-{i} {i})"));
    }
    vm.eval(&source).unwrap();
    vm.eval("((lambda (local) (+ 1 (car local))) 42)")
        .unwrap_err();
    assert!(vm.debug_snapshot(None).globals.len() >= 1024);
    vm.start("kept").unwrap();
    let instructions = vm.statistics().instructions;
    THRESHOLD.store(1, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut yielded = true;
    for _ in 0..8 {
        yielded &= matches!(vm.run_slice(1), Ok(parrot_scheme_rust::RunState::Yielded));
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(yielded);
    assert_eq!(vm.statistics().instructions, instructions);
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "old debug cleanup allocated"
    );
    COUNT_PRINT_ALLOCATIONS.store(false, Ordering::Relaxed);
    let input = Datum::String("refused-import".repeat(1024));
    ACTIVE.store(true, Ordering::Relaxed);
    let failure = vm.import_value(&input, true).unwrap_err();
    let mut cancellation = None;
    if allocation_mode(&mode) == "cancel" {
        vm.cancel();
        cancellation = Some(vm.run_slice(1).unwrap_err());
    }
    if allocation_mode(&mode) == "drop" {
        drop(vm);
        ACTIVE.store(false, Ordering::Relaxed);
    } else {
        // Persistent refusal is still in effect here. Ordinary debug pages do
        // not allocate; later frame/GC storage may refuse and retain ownership.
        for _ in 0..64 {
            if vm
                .collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .is_err()
            {
                break;
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        if let Some(error) = cancellation {
            assert_eq!(error.kind, ErrorKind::Cancelled);
        } else {
            loop {
                if let parrot_scheme_rust::RunState::Complete(result) = vm.run_slice(1000).unwrap()
                {
                    assert_eq!(result.values, ["42"]);
                    break;
                }
            }
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
}

#[test]
fn plan_retirement_invalidation_and_cleanup_allocate_nothing_and_recover_after_refusal() {
    const NAME: &str =
        "plan_retirement_invalidation_and_cleanup_allocate_nothing_and_recover_after_refusal";
    const CHILD: &str = "PARROT_SCHEME_PLAN_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let mut vm = Vm::default();
    vm.eval("(define kept 42)").unwrap();
    let mut roots = Vec::new();
    for i in 0..4096 {
        roots.push(
            vm.import_value(&Datum::symbol(format!("plan-root-{i}")), true)
                .unwrap(),
        );
    }
    for _ in 0..16 {
        assert!(
            vm.collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .unwrap()
                .is_pending()
        );
    }
    drop(roots.pop());
    let new_root = vm.import_value(&Datum::Boolean(false), true).unwrap();
    let instructions = vm.statistics().instructions;
    THRESHOLD.store(1, Ordering::Relaxed);
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut pending = true;
    for _ in 0..9 {
        pending &= matches!(
            vm.collect_garbage_slice(core::num::NonZeroUsize::MIN),
            Ok(core::task::Poll::Pending)
        );
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(pending);
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "plan invalidation/cleanup allocated"
    );
    assert_eq!(vm.statistics().instructions, instructions);
    COUNT_PRINT_ALLOCATIONS.store(false, Ordering::Relaxed);
    let input = Datum::String("reject-plan-import".repeat(1024));
    ACTIVE.store(true, Ordering::Relaxed);
    let failure = vm.import_value(&input, true).unwrap_err();
    if allocation_mode(&mode) == "drop" {
        drop(vm);
        ACTIVE.store(false, Ordering::Relaxed);
    } else {
        // The remaining old pages require no allocation; new trace setup may
        // refuse, retaining the active heap for a later attempt.
        for _ in 0..128 {
            if vm
                .collect_garbage_slice(core::num::NonZeroUsize::MIN)
                .is_err()
            {
                break;
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.export_value(&new_root).unwrap(), Datum::Boolean(false));
        assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
    }
    assert_eq!(failure.kind, ErrorKind::Resource);
    assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
}

#[test]
fn heap_roots_retirement_wide_host_roots_recover_or_drop_at_every_gc_allocation_refusal() {
    const NAME: &str =
        "heap_roots_retirement_wide_host_roots_recover_or_drop_at_every_gc_allocation_refusal";
    const CHILD: &str = "PARROT_SCHEME_HEAP_ROOTS_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    let discard = allocation_mode(&mode) == "drop";
    fn setup() -> (Vm, Vec<Root>) {
        let mut vm = Vm::default();
        vm.eval("(define kept 42)").unwrap();
        let mut roots = Vec::new();
        for i in 0..4096 {
            roots.push(
                vm.import_value(&Datum::symbol(format!("wide-host-root-{i}")), true)
                    .unwrap(),
            );
        }
        (vm, roots)
    }
    let (mut vm, roots) = setup();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let calibration = vm.try_collect_garbage();
    ACTIVE.store(false, Ordering::Relaxed);
    calibration.unwrap();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total >= 5);
    drop(vm);
    drop(roots);
    let mut saw_marks = false;
    let mut saw_queue = false;
    for ordinal in 1..=total {
        let (mut vm, roots) = setup();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..100_000 {
            match vm.collect_garbage_slice(core::num::NonZeroUsize::MIN) {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(core::task::Poll::Ready(())) => break,
                Ok(core::task::Poll::Pending) => {}
            }
        }
        // Retrying while failure remains active may only retain or advance
        // cleanup. Source/root admission must not consume a queue on refusal.
        for _ in 0..8 {
            let _ = vm.collect_garbage_slice(core::num::NonZeroUsize::MIN);
        }
        if discard {
            drop(vm);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            vm.try_collect_garbage().unwrap();
            assert_eq!(
                vm.export_value(roots.last().unwrap()).unwrap(),
                Datum::symbol("wide-host-root-4095")
            );
            assert_eq!(vm.eval("kept").unwrap().values, ["42"]);
        }
        let error =
            failure.expect("every calibrated GC allocation must return a recoverable error");
        assert_eq!(error.kind, ErrorKind::Resource, "ordinal {ordinal}");
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        saw_marks |= error.message == "GC code marks allocation failed";
        saw_queue |= error.message == "GC trace workspace allocation failed";
    }
    if !persistent {
        assert!(saw_marks && saw_queue);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn continuation_source_actual_workspace_refusals_preserve_or_drop_the_last_owner() {
    use parrot_scheme_rust::test_support::ContinuationCursorProbe;
    const NAME: &str =
        "continuation_source_actual_workspace_refusals_preserve_or_drop_the_last_owner";
    const CHILD: &str = "PARROT_SCHEME_CONTINUATION_SOURCE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let discard = allocation_mode(&mode) == "drop";
    let mut probe = ContinuationCursorProbe::new().unwrap();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    probe.discard();
    let first = probe.step();
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(!first.unwrap());
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "handoff/first cleanup allocated"
    );
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.step() {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    assert_eq!(probe.references(), 1);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        total > 32,
        "deep retirement must exercise growing fixed links"
    );
    drop(probe);
    for ordinal in 1..=total {
        let mut probe = ContinuationCursorProbe::new().unwrap();
        probe.discard();
        assert!(!probe.step().unwrap());
        let base = probe.heap_bytes();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.step() {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(probe.heap_bytes() >= base);
            probe.discard();
            probe.recover().unwrap();
            assert_eq!(probe.references(), 1);
            assert_eq!(probe.heap_bytes(), base);
        }
        assert_eq!(
            failure
                .expect("each calibrated allocation must refuse")
                .kind,
            ErrorKind::Resource
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn continuation_source_failed_future_retains_owner_after_real_trace_refusals() {
    use parrot_scheme_rust::test_support::ContinuationCursorProbe;
    const NAME: &str = "continuation_source_failed_future_retains_owner_after_real_trace_refusals";
    const CHILD: &str = "PARROT_SCHEME_CONTINUATION_SOURCE_TRACE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    let discard = allocation_mode(&mode) == "drop";
    let mut probe = ContinuationCursorProbe::tracing().unwrap();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.trace_slice() {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total > 0);
    drop(probe);
    let mut saw_future_failure = false;
    for ordinal in 1..=total {
        let mut probe = ContinuationCursorProbe::tracing().unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.trace_slice() {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        let detached = probe.detach_source();
        probe.discard();
        let count = probe.references();
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            probe.recover().unwrap();
            assert_eq!(probe.references(), 1);
        }
        detached.unwrap();
        assert!(
            count >= 4097,
            "failed future destroyed the source before retirement"
        );
        let error = failure.expect("each trace allocation must refuse");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        saw_future_failure |= error.message == "Continuation root stack allocation failed";
    }
    if !persistent {
        assert!(saw_future_failure);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn source_retirement_actual_allocator_refusals_recover_or_drop_without_allocation() {
    use parrot_scheme_rust::test_support::SourceRetirementProbe;
    use parrot_scheme_rust::{
        SourceExpansion, SourceIdentity, SourceName, SourceRevision, SourceSpan,
    };
    const NAME: &str =
        "source_retirement_actual_allocator_refusals_recover_or_drop_without_allocation";
    const CHILD: &str = "PARROT_SCHEME_SOURCE_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let discard = allocation_mode(&mode) == "drop";
    let revision = SourceRevision::try_new(SourceIdentity::text("retire", "")).unwrap();
    let leaf = || SourceSpan {
        name: SourceName::from_static("retire"),
        source: Some(revision.clone()),
        start_byte: 0,
        end_byte: 0,
        line: 1,
        column: 1,
        origin: None,
        expansion: None,
    };
    let tree = || {
        let mut span = leaf();
        for _ in 0..32 {
            span = SourceSpan {
                origin: Some(triomphe::Arc::new(span)),
                expansion: Some(triomphe::Arc::new(SourceExpansion {
                    keyword: String::new(),
                    invocation: leaf(),
                    definition: leaf(),
                })),
                ..leaf()
            };
        }
        span
    };
    let span = tree();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut probe = SourceRetirementProbe::new(span);
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "handoff allocated"
    );
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.step(usize::MAX) {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    assert_eq!(revision.strong_count(), 1);
    assert_eq!(probe.workspace_bytes(), 0);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total >= 32);
    drop(probe);
    for ordinal in 1..=total {
        let mut probe = SourceRetirementProbe::new(tree());
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.step(usize::MAX) {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        let before_drop = PRINT_ALLOCATION.load(Ordering::Relaxed);
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(
                PRINT_ALLOCATION.load(Ordering::Relaxed),
                before_drop,
                "Drop allocated"
            );
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(revision.strong_count() > 1);
            let mut complete = false;
            for _ in 0..10000 {
                if probe.step(usize::MAX).unwrap() {
                    complete = true;
                    break;
                }
            }
            assert!(complete);
            assert_eq!(probe.workspace_bytes(), 0);
        }
        assert_eq!(
            failure.expect("calibrated allocation must refuse").kind,
            ErrorKind::Resource
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert_eq!(revision.strong_count(), 1);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn syntax_retirement_actual_allocator_refusals_recover_or_drop_without_allocation() {
    use parrot_scheme_rust::test_support::SyntaxRetirementProbe;
    const NAME: &str =
        "syntax_retirement_actual_allocator_refusals_recover_or_drop_without_allocation";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let discard = allocation_mode(&mode) == "drop";
    let mut probe = SyntaxRetirementProbe::new();
    let (marker, revision) = probe.witnesses();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    probe.start();
    ACTIVE.store(false, Ordering::Relaxed);
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "handoff allocated"
    );
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.step() {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    assert_eq!(probe.references(), (2, 2));
    assert_eq!(probe.workspace_bytes(), 0);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total > 32);
    drop(probe);
    assert_eq!(triomphe::Arc::strong_count(&marker), 1);
    assert_eq!(revision.strong_count(), 1);
    for ordinal in 1..=total {
        let mut probe = SyntaxRetirementProbe::new();
        let (marker, revision) = probe.witnesses();
        probe.start();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.step() {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        let before_drop = PRINT_ALLOCATION.load(Ordering::Relaxed);
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(
                PRINT_ALLOCATION.load(Ordering::Relaxed),
                before_drop,
                "Drop allocated"
            );
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            let mut complete = false;
            for _ in 0..10000 {
                if probe.step().unwrap() {
                    complete = true;
                    break;
                }
            }
            assert!(complete);
            assert_eq!(probe.workspace_bytes(), 0);
            assert_eq!(probe.references(), (2, 2));
            drop(probe);
        }
        assert_eq!(
            failure
                .expect("each calibrated allocation must refuse")
                .kind,
            ErrorKind::Resource
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert_eq!(triomphe::Arc::strong_count(&marker), 1);
        assert_eq!(revision.strong_count(), 1);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn syntax_retirement_cursor_actual_workspace_refusals_preserve_or_drop_the_last_owner() {
    use parrot_scheme_rust::test_support::SyntaxCursorProbe;
    const NAME: &str =
        "syntax_retirement_cursor_actual_workspace_refusals_preserve_or_drop_the_last_owner";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_SOURCE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let discard = allocation_mode(&mode) == "drop";
    let mut probe = SyntaxCursorProbe::new().unwrap();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
    FAILED_BYTES.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    probe.discard();
    let first = probe.step();
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(!first.unwrap());
    assert_eq!(
        PRINT_ALLOCATION.load(Ordering::Relaxed),
        0,
        "handoff/first cleanup allocated"
    );
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.step() {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    assert_eq!(probe.references(), 1);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        total > 32,
        "deep retirement must exercise growing fixed links"
    );
    drop(probe);
    for ordinal in 1..=total {
        let mut probe = SyntaxCursorProbe::new().unwrap();
        probe.discard();
        assert!(!probe.step().unwrap());
        let base = probe.heap_bytes();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.step() {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(probe.heap_bytes() >= base);
            probe.discard();
            probe.recover().unwrap();
            assert_eq!(probe.references(), 1);
            assert_eq!(probe.heap_bytes(), base);
        }
        assert_eq!(
            failure
                .expect("each calibrated allocation must refuse")
                .kind,
            ErrorKind::Resource
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn syntax_retirement_cursor_failed_future_retains_owner_after_real_trace_refusals() {
    use parrot_scheme_rust::test_support::SyntaxCursorProbe;
    const NAME: &str =
        "syntax_retirement_cursor_failed_future_retains_owner_after_real_trace_refusals";
    const CHILD: &str = "PARROT_SCHEME_SYNTAX_SOURCE_TRACE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    let persistent = mode.ends_with(":persistent");
    let discard = allocation_mode(&mode) == "drop";
    let mut probe = SyntaxCursorProbe::tracing().unwrap();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut complete = false;
    for _ in 0..10000 {
        match probe.trace_slice() {
            Ok(true) => {
                complete = true;
                break;
            }
            Ok(false) => {}
            Err(_) => break,
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    assert!(complete);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!(total > 0);
    drop(probe);
    let mut saw_future_failure = false;
    for ordinal in 1..=total {
        let mut probe = SyntaxCursorProbe::tracing().unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let mut failure = None;
        for _ in 0..10000 {
            match probe.trace_slice() {
                Err(error) => {
                    failure = Some(error);
                    break;
                }
                Ok(true) => break,
                Ok(false) => {}
            }
        }
        let detached = probe.detach_source();
        probe.discard();
        let count = probe.references();
        if discard {
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
        } else {
            ACTIVE.store(false, Ordering::Relaxed);
            probe.recover().unwrap();
            assert_eq!(probe.references(), 1);
        }
        detached.unwrap();
        assert!(
            count >= 4097,
            "failed future destroyed the source before retirement"
        );
        let error = failure.expect("each trace allocation must refuse");
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        saw_future_failure |= error.message == "Syntax root stack allocation failed";
    }
    if !persistent {
        assert!(saw_future_failure);
    }
}

#[cfg(feature = "test-support")]
#[test]
fn reset_retirement_real_allocator_handoff_recovery_and_drop() {
    use parrot_scheme_rust::test_support::ResetRetirementProbe;
    const NAME: &str = "reset_retirement_real_allocator_handoff_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_RESET_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["handoff", "resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    fn drain(p: &mut ResetRetirementProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            if p.advance()? {
                return Ok(());
            }
        }
        panic!("reset cleanup stalled");
    }
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    if allocation_mode(&mode) == "handoff" {
        let mut p = ResetRetirementProbe::new().unwrap();
        let before = p.references();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        p.handoff();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        assert_eq!(p.references(), before);
        ACTIVE.store(true, Ordering::Relaxed);
        drop(p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        return;
    }
    let mut p = ResetRetirementProbe::new().unwrap();
    p.handoff();
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = drain(&mut p);
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    assert_eq!(p.references(), 1);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..512).contains(&total));
    for ordinal in 1..=total {
        let mut p = ResetRetirementProbe::new().unwrap();
        p.handoff();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(p.references() > 1);
        if allocation_mode(&mode) == "drop" {
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            drop(p);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        } else {
            drain(&mut p).unwrap();
            assert_eq!(p.references(), 1);
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn delivery_retirement_real_allocator_handoff_recovery_and_drop() {
    use parrot_scheme_rust::test_support::DeliveryRetirementProbe;
    const NAME: &str = "delivery_retirement_real_allocator_handoff_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_DELIVERY_RETIRE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["handoff", "resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    fn drain(p: &mut DeliveryRetirementProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            if p.advance()? {
                return Ok(());
            }
        }
        panic!("reset cleanup stalled");
    }
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    if allocation_mode(&mode) == "handoff" {
        let mut p = DeliveryRetirementProbe::new().unwrap();
        let before = p.references();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        p.handoff().unwrap();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        assert_eq!(p.references(), before);
        ACTIVE.store(true, Ordering::Relaxed);
        drop(p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        return;
    }
    let mut p = DeliveryRetirementProbe::new().unwrap();
    p.handoff().unwrap();
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = drain(&mut p);
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    assert_eq!(p.references(), 1);
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..512).contains(&total));
    for ordinal in 1..=total {
        let mut p = DeliveryRetirementProbe::new().unwrap();
        p.handoff().unwrap();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(p.references() > 1);
        if allocation_mode(&mode) == "drop" {
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            drop(p);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        } else {
            drain(&mut p).unwrap();
            assert_eq!(p.references(), 1);
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn dynamic_update_real_allocator_handoff_recovery_and_drop() {
    use parrot_scheme_rust::test_support::DynamicUpdateProbe;
    const NAME: &str = "dynamic_update_real_allocator_handoff_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_DYNAMIC_UPDATE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["handoff", "resume", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    fn drain(p: &mut DynamicUpdateProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            if p.advance()? {
                return Ok(());
            }
        }
        panic!("reset cleanup stalled");
    }
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    DENY_PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    if allocation_mode(&mode) == "handoff" {
        let mut p = DynamicUpdateProbe::new().unwrap();
        let before = p.references();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        p.handoff();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        assert_eq!(p.references(), before);
        ACTIVE.store(true, Ordering::Relaxed);
        drop(p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        return;
    }
    let mut p = DynamicUpdateProbe::new().unwrap();
    p.handoff();
    PRINT_ALLOCATION.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let result = drain(&mut p);
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    assert_eq!(p.references(), 1);
    assert!(p.ordered());
    let expected_usage = p.usage();
    let total = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..512).contains(&total));
    for ordinal in 1..=total {
        let mut p = DynamicUpdateProbe::new().unwrap();
        p.handoff();
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = drain(&mut p);
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        assert!(p.references() > 1);
        if allocation_mode(&mode) == "drop" {
            PRINT_ALLOCATION.store(0, Ordering::Relaxed);
            DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            drop(p);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        } else {
            drain(&mut p).unwrap();
            assert_eq!(p.references(), 1);
            assert!(p.ordered());
            assert_eq!(p.usage(), expected_usage);
        }
    }
}
#[cfg(feature = "test-support")]
#[test]
fn record_temporaries_real_allocator_rejections_preserve_recovery_and_drop() {
    use parrot_scheme_rust::test_support::RecordTemporaryProbe;
    const NAME: &str = "record_temporaries_real_allocator_rejections_preserve_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_RECORD_TEMPORARY_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for (kind, width, seed) in (9..12)
        .flat_map(|kind| [(kind, 17, 0), (kind, 257, 0)])
        .chain([(9, 17, 64), (9, 17, 4095)])
    {
        let mut probe = RecordTemporaryProbe::new(kind, width).unwrap();
        probe.seed_uids(seed).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!(
                "record temporary rejection: kind {kind}, width {width}, seed {seed}, request {ordinal}/{requests}"
            );
            let mut probe = RecordTemporaryProbe::new(kind, width).unwrap();
            probe.seed_uids(seed).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            probe.assert_unpublished(usage);
            if seed > 0 {
                probe.check_uids(seed);
            }
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                ACTIVE.store(true, Ordering::Relaxed);
                let mut done = false;
                for _ in 0..1000 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
                if seed > 0 {
                    probe.retry_uid(seed).unwrap();
                }
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_temporaries_real_allocator_rejections_retain_export_and_recover() {
    use parrot_scheme_rust::test_support::EnvironmentTemporaryProbe;
    const NAME: &str =
        "environment_temporaries_real_allocator_rejections_retain_export_and_recover";
    const CHILD: &str = "PARROT_SCHEME_ENVIRONMENT_TEMPORARY_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    fn drain(probe: &mut EnvironmentTemporaryProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            if probe.advance()? {
                return Ok(());
            }
        }
        panic!("export retirement stalled")
    }
    for kind in 0..4 {
        let mut probe = EnvironmentTemporaryProbe::new(kind, 17).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("export rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = EnvironmentTemporaryProbe::new(kind, 17).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(probe.heap_usage(), usage);
            reset(1);
            ACTIVE.store(true, Ordering::Relaxed);
            let attempt = drain(&mut probe);
            ACTIVE.store(false, Ordering::Relaxed);
            if let Err(error) = attempt {
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            }
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                drain(&mut probe).unwrap();
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_temporaries_real_allocator_rejections_retain_complete_inputs() {
    use parrot_scheme_rust::test_support::EnvironmentInputProbe;
    const NAME: &str = "environment_temporaries_real_allocator_rejections_retain_complete_inputs";
    const CHILD: &str = "PARROT_SCHEME_ENVIRONMENT_INPUT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    fn drain(probe: &mut EnvironmentInputProbe) -> parrot_scheme_rust::Result<()> {
        for _ in 0..100000 {
            if probe.advance()? {
                return Ok(());
            }
        }
        panic!("export retirement stalled")
    }
    for kind in 0..2 {
        let mut probe = EnvironmentInputProbe::new(kind, 17).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        let expected = if kind == 0 {
            ErrorKind::Assertion
        } else {
            ErrorKind::Library
        };
        assert_eq!(outcome.unwrap_err().kind, expected);
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..4096).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("input rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = EnvironmentInputProbe::new(kind, 17).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            let error = result.unwrap_err();
            assert!(
                error.kind == ErrorKind::Resource
                    || error.kind == expected && EnvironmentInputProbe::diagnostic_failed(&error),
                "request {ordinal}: {error:?}"
            );
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(probe.heap_usage(), usage);
            reset(1);
            ACTIVE.store(true, Ordering::Relaxed);
            let attempt = drain(&mut probe);
            ACTIVE.store(false, Ordering::Relaxed);
            if let Err(error) = attempt {
                assert_eq!(error.kind, ErrorKind::Resource);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            }
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                drain(&mut probe).unwrap();
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn condition_temporaries_real_allocator_rejections_preserve_recovery_and_drop() {
    use parrot_scheme_rust::test_support::ConditionTemporaryProbe;
    const NAME: &str = "condition_temporaries_real_allocator_rejections_preserve_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_CONDITION_TEMPORARY_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in 6..10 {
        let mut probe = ConditionTemporaryProbe::new(kind, 17).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("condition temporary rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = ConditionTemporaryProbe::new(kind, 17).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            if kind <= 7 {
                assert_eq!(probe.heap_usage(), usage);
            }
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                ACTIVE.store(true, Ordering::Relaxed);
                let mut done = false;
                for _ in 0..1000 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn condition_temporaries_semantic_failures_retain_payload_and_primary_error() {
    use parrot_scheme_rust::test_support::ConditionTemporaryProbe;
    const NAME: &str = "condition_temporaries_semantic_failures_retain_payload_and_primary_error";
    const CHILD: &str = "PARROT_SCHEME_CONDITION_SEMANTIC_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in [0, 1, 2, 4] {
        let mut probe = ConditionTemporaryProbe::new(kind, 17).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        let expected = match kind {
            0 => ErrorKind::Assertion,
            1 => ErrorKind::Restriction,
            4 => ErrorKind::State,
            _ => ErrorKind::Resource,
        };
        assert_eq!(outcome.unwrap_err().kind, expected);
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!("condition temporary rejection: kind {kind}, request {ordinal}/{requests}");
            let mut probe = ConditionTemporaryProbe::new(kind, 17).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            let failure = result.unwrap_err();
            assert!(
                failure.kind == ErrorKind::Resource
                    || failure.kind == expected
                        && ConditionTemporaryProbe::diagnostic_failed(&failure),
                "kind {kind} request {ordinal}: {failure:?}"
            );
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(probe.heap_usage(), usage);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                ACTIVE.store(true, Ordering::Relaxed);
                let mut done = false;
                for _ in 0..4096 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_publication_real_allocator_rejections_preserve_imports_recovery_and_drop() {
    use parrot_scheme_rust::test_support::EnvironmentPublicationProbe;
    const NAME: &str =
        "environment_publication_real_allocator_rejections_preserve_imports_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_ENVIRONMENT_PUBLICATION_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in 0..2 {
        let mut probe = EnvironmentPublicationProbe::new(kind, 4096).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..64).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!(
                "environment publication rejection: kind {kind}, request {ordinal}/{requests}"
            );
            let mut probe = EnvironmentPublicationProbe::new(kind, 4096).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(probe.heap_usage(), usage);
            assert_eq!(probe.references(), 4097);
            if kind == 1 {
                assert_eq!(probe.table_len(), 4096);
            }
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                let before = probe.references();
                ACTIVE.store(true, Ordering::Relaxed);
                let rejected = probe.advance();
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(rejected.unwrap_err().kind, ErrorKind::Resource);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
                assert_eq!(probe.references(), before);
                // Retirement needs fallible workspace; rejection must preserve
                // all owners. Resume after the allocator becomes available.
                let mut done = false;
                for _ in 0..4096 {
                    let before = probe.references();
                    done = probe.advance().unwrap();
                    assert!(before.saturating_sub(probe.references()) <= 64);
                    if done {
                        break;
                    }
                }
                assert!(done);
                assert_eq!(probe.references(), 1);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_publication_reports_real_allocator_rejections_preserve_recovery() {
    use parrot_scheme_rust::test_support::ReportEnvironmentProbe;
    const NAME: &str =
        "environment_publication_reports_real_allocator_rejections_preserve_recovery";
    const CHILD: &str = "PARROT_SCHEME_REPORT_ENVIRONMENT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for (restricted, syntax_only) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut probe = ReportEnvironmentProbe::new(restricted, syntax_only).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..16384).contains(&requests));
        probe.recover().unwrap();
        let mut ordinals = vec![1, requests.min(3)];
        if requests > 3 {
            ordinals.push(requests);
        }
        ordinals.sort_unstable();
        ordinals.dedup();
        if std::env::var_os("PARROT_SCHEME_REPORT_ENVIRONMENT_ALL_REQUESTS").is_some() {
            ordinals = (1..=requests).collect();
        }
        for ordinal in ordinals {
            eprintln!(
                "report environment rejection: restricted={restricted}, syntax={syntax_only}, selected request {ordinal}/{requests}"
            );
            let mut probe = ReportEnvironmentProbe::new(restricted, syntax_only).unwrap();
            let usage = probe.heap_usage();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let outcome = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(probe.heap_usage(), usage);
            let mut done = false;
            for _ in 0..4096 {
                done = probe.advance().unwrap();
                if done {
                    break;
                }
            }
            assert!(done);
            probe.recover().unwrap();
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_publication_gc_real_allocator_rejections_preserve_charge_recovery_and_drop() {
    use parrot_scheme_rust::test_support::EnvironmentGcProbe;
    const NAME: &str =
        "environment_publication_gc_real_allocator_rejections_preserve_charge_recovery_and_drop";
    const CHILD: &str = "PARROT_SCHEME_ENVIRONMENT_GC_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    {
        let mut probe = EnvironmentGcProbe::new().unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..64).contains(&requests));
        assert_eq!(probe.references(), 1);
        for ordinal in 1..=requests {
            eprintln!("environment publication rejection: GC request {ordinal}/{requests}");
            let mut probe = EnvironmentGcProbe::new().unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(probe.retained_charge_is_exact());
            assert!(probe.references() > 1);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn environment_publication_compiled_real_allocator_rejections_preserve_retry_and_drop() {
    use parrot_scheme_rust::test_support::CompiledEnvironmentProbe;
    const NAME: &str =
        "environment_publication_compiled_real_allocator_rejections_preserve_retry_and_drop";
    const CHILD: &str = "PARROT_SCHEME_COMPILED_ENVIRONMENT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in [false, true] {
        let mut probe = CompiledEnvironmentProbe::new(kind).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&requests));
        probe.recover().unwrap();
        for ordinal in 1..=requests {
            eprintln!(
                "environment publication rejection: kind {kind}, request {ordinal}/{requests}"
            );
            let mut probe = CompiledEnvironmentProbe::new(kind).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                let mut done = false;
                for _ in 0..4096 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                assert!(done);
                probe.recover().unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn library_state_real_allocator_rejections_are_atomic_and_recoverable() {
    use parrot_scheme_rust::test_support::LibraryStateProbe;
    const NAME: &str = "library_state_real_allocator_rejections_are_atomic_and_recoverable";
    const CHILD: &str = "PARROT_SCHEME_LIBRARY_STATE_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for existing in [0, 4, 64] {
        for empty_frames in [false, true] {
            let mut probe = LibraryStateProbe::new(existing, empty_frames).unwrap();
            reset(0);
            ACTIVE.store(true, Ordering::Relaxed);
            let outcome = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert!(outcome.unwrap());
            let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
            assert!(requests < 16);
            if existing == 0 {
                assert!(requests > 0);
            }
            probe.recover().unwrap();
            for ordinal in 1..=requests {
                eprintln!(
                    "library state: existing {existing}, empty frames {empty_frames}, request {ordinal}/{requests}"
                );
                let mut probe = LibraryStateProbe::new(existing, empty_frames).unwrap();
                reset(ordinal);
                ACTIVE.store(true, Ordering::Relaxed);
                let outcome = probe.perform();
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
                assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
                assert!(probe.rejected_without_publication());
                if allocation_mode(&mode) == "drop" {
                    reset(1);
                    ACTIVE.store(true, Ordering::Relaxed);
                    drop(probe);
                    ACTIVE.store(false, Ordering::Relaxed);
                    assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                } else {
                    probe.recover().unwrap();
                }
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn library_state_completion_allocation_refusal_preserves_state_and_retry() {
    use parrot_scheme_rust::test_support::LibraryStateProbe;
    const NAME: &str = "library_state_completion_allocation_refusal_preserves_state_and_retry";
    const CHILD: &str = "PARROT_SCHEME_LIBRARY_COMPLETION_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for existing in [0, 4, 64] {
        let mut probe = LibraryStateProbe::new(existing, false).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = probe.complete();
        ACTIVE.store(false, Ordering::Relaxed);
        result.unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!(requests > 0 && requests < 16);
        probe.recover_completion().unwrap();
        for ordinal in 1..=requests {
            let mut probe = LibraryStateProbe::new(existing, false).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let result = probe.complete();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert!(!probe.completed());
            assert!(probe.rejected_without_publication());
            if allocation_mode(&mode) == "drop" {
                reset(1);
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                probe.recover_completion().unwrap();
            }
        }
        // The normal false -> true transition only changes an existing entry.
        let mut probe = LibraryStateProbe::new(existing, false).unwrap();
        assert!(probe.perform().unwrap());
        reset(1);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = probe.complete();
        ACTIVE.store(false, Ordering::Relaxed);
        result.unwrap();
        assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        assert!(probe.completed());
    }
}

#[cfg(feature = "test-support")]
#[test]
fn collection_snapshots_every_allocation_failure_can_recover_or_drop() {
    use parrot_scheme_rust::test_support::CollectionSnapshotProbe;
    const NAME: &str = "collection_snapshots_every_allocation_failure_can_recover_or_drop";
    const CHILD: &str = "PARROT_SCHEME_COLLECTION_SNAPSHOT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(ordinal: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for (kind, scheduled) in [0, 1, 2, 3, 5, 6, 7, 8, 9]
        .into_iter()
        .map(|kind| (kind, false))
        .chain([1, 2, 3, 5, 6].into_iter().map(|kind| (kind, true)))
    {
        let exercise = |probe: &mut CollectionSnapshotProbe| {
            if scheduled {
                probe.perform_scheduled()
            } else {
                probe.perform()
            }
        };
        let mut probe = CollectionSnapshotProbe::new(kind, 65).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let outcome = exercise(&mut probe);
        ACTIVE.store(false, Ordering::Relaxed);
        outcome.unwrap();
        let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..64).contains(&count));
        for ordinal in 1..=count {
            eprintln!("kind {kind}, scheduled {scheduled}, request {ordinal}/{count}");
            let mut probe = CollectionSnapshotProbe::new(kind, 65).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let outcome = exercise(&mut probe);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
            } else {
                let mut done = false;
                ACTIVE.store(true, Ordering::Relaxed);
                for _ in 0..512 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                exercise(&mut probe).unwrap();
                probe.recover().unwrap();
                continue;
            }
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn bytecode_objects_real_allocation_failure_returns_resource_and_preserves_session() {
    use parrot_scheme_rust::test_support::BytecodeObjectsProbe;
    const NAME: &str =
        "bytecode_objects_real_allocation_failure_returns_resource_and_preserves_session";
    const CHILD: &str = "PARROT_SCHEME_BYTECODE_OBJECT_OOM";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    fn reset(n: usize) {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(n, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        LATER_DENIALS.store(0, Ordering::Relaxed);
    }
    for kind in 0..4 {
        let mut probe = BytecodeObjectsProbe::new(kind, 8).unwrap();
        reset(0);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        result.unwrap();
        let count = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..256).contains(&count));
        for ordinal in 1..=count {
            eprintln!("construction {kind}, request {ordinal}/{count}");
            let mut probe = BytecodeObjectsProbe::new(kind, 8).unwrap();
            reset(ordinal);
            ACTIVE.store(true, Ordering::Relaxed);
            let outcome = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(outcome.unwrap_err().kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            reset(1);
            if allocation_mode(&mode) == "drop" {
                ACTIVE.store(true, Ordering::Relaxed);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
            } else {
                let mut done = false;
                ACTIVE.store(true, Ordering::Relaxed);
                for _ in 0..2048 {
                    done = probe.advance().unwrap();
                    if done {
                        break;
                    }
                }
                ACTIVE.store(false, Ordering::Relaxed);
                assert!(done);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
                probe.recover().unwrap();
                continue;
            }
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn port_objects_valid_token_allocation_refusal_is_recoverable() {
    use parrot_scheme_rust::test_support::InvokeInputProbe;
    const NAME: &str = "port_objects_valid_token_allocation_refusal_is_recoverable";
    const CHILD: &str = "PARROT_SCHEME_PORT_TOKEN_START_REFUSAL";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(NAME, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    let arm = |ordinal| {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
    };
    let mut original = InvokeInputProbe::token_start(129).unwrap();
    arm(0);
    let result = original.perform();
    ACTIVE.store(false, Ordering::Relaxed);
    result.unwrap();
    let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
    assert!((1..256).contains(&requests));
    for ordinal in 1..=requests {
        let mut probe = InvokeInputProbe::token_start(129).unwrap();
        arm(ordinal);
        let result = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        assert_eq!(
            result.unwrap_err().kind,
            ErrorKind::Resource,
            "request {ordinal}"
        );
        assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
        if allocation_mode(&mode) == "drop" {
            arm(1);
            drop(probe);
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
        } else {
            probe.recover().unwrap();
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn port_objects_position_publication_recovers_at_each_allocation() {
    use parrot_scheme_rust::test_support::InvokeInputProbe;
    const TEST: &str = "port_objects_position_publication_recovers_at_each_allocation";
    const CHILD: &str = "PARROT_SCHEME_CUSTOM_POSITION_PUBLICATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["recover", "drop"]);
        return;
    };
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    let arm = |ordinal| {
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
    };
    for name in [
        "%custom-position-result",
        "%custom-seek-result",
        "%custom-marked-result",
    ] {
        let (mut probe, root) = InvokeInputProbe::custom_position(name).unwrap();
        arm(0);
        let result = probe.perform();
        ACTIVE.store(false, Ordering::Relaxed);
        result.unwrap();
        probe.check_position(&root, name, true).unwrap();
        let requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
        assert!((1..128).contains(&requests));
        for ordinal in 1..=requests {
            let (mut probe, root) = InvokeInputProbe::custom_position(name).unwrap();
            arm(ordinal);
            let result = probe.perform();
            ACTIVE.store(false, Ordering::Relaxed);
            assert_eq!(
                result.unwrap_err().kind,
                ErrorKind::Resource,
                "{name} #{ordinal}"
            );
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            probe.check_position(&root, name, false).unwrap();
            if allocation_mode(&mode) == "drop" {
                arm(1);
                drop(root);
                drop(probe);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            } else {
                probe.recover().unwrap();
                probe.check_position(&root, name, false).unwrap();
            }
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn port_objects_host_reference_last_owner_survives_all_publication_stages() {
    use parrot_scheme_rust::test_support::prepare_host_reference_publication;
    use std::sync::Arc;
    const TEST: &str = "port_objects_host_reference_last_owner_survives_all_publication_stages";
    const CHILD: &str = "PARROT_SCHEME_HOST_REFERENCE_PUBLICATION";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["unique", "shared"]);
        return;
    };
    struct Payload(Arc<AtomicUsize>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let kind = HostType::<Payload>::new("drop-probe").unwrap();
    limit_injection_to_current_thread();
    COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
    PERSISTENT.store(mode.ends_with(":persistent"), Ordering::Relaxed);
    let mut requests = 0;
    for ordinal in 0..16 {
        let mut vm = Vm::default();
        let _held = prepare_host_reference_publication(&mut vm).unwrap();
        let drops = Arc::new(AtomicUsize::new(0));
        let reference = kind.wrap(Payload(drops.clone())).unwrap();
        let alias = (allocation_mode(&mode) == "shared").then(|| reference.clone());
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.import_reference(reference);
        ACTIVE.store(false, Ordering::Relaxed);
        if ordinal == 0 {
            requests = PRINT_ALLOCATION.load(Ordering::Relaxed);
            assert_eq!(requests, 3, "root table, managed slot, sweep bookkeeping");
            drop(result.unwrap());
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(drops.load(Ordering::SeqCst), usize::from(alias.is_none()));
        }
        if let Some(alias) = alias {
            let root = vm.import_reference(alias).unwrap();
            vm.try_collect_garbage().unwrap();
            assert!(kind.accepts(&vm.export_reference(&root).unwrap()));
            drop(root);
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        drop(vm);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        if ordinal == requests {
            break;
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
fn shared_owners_nested_syntax_disposal_is_stack_safe_and_allocation_free() {
    use parrot_scheme_rust::test_support::SyntaxRetirementProbe;
    use std::sync::{Arc, Barrier};
    const NAME: &str = "shared_owners_nested_syntax_disposal_is_stack_safe_and_allocation_free";
    const CHILD: &str = "PARROT_SCHEME_SHARED_SYNTAX_DROP";
    let Ok(mode) = std::env::var(CHILD) else {
        run_container_children(NAME, CHILD, &["pattern-last", "template-last", "race"]);
        return;
    };
    for _ in 0..8 {
        let (pattern, template) = SyntaxRetirementProbe::shared_pair();
        let (marker, revision) = pattern.witnesses();
        let gate = Arc::new(Barrier::new(2));
        let (first, last) = if mode == "pattern-last" {
            (template, pattern)
        } else {
            (pattern, template)
        };
        let other = gate.clone();
        let racing = mode == "race";
        let worker = std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                if racing {
                    other.wait();
                }
                drop(first);
                if !racing {
                    other.wait();
                }
            })
            .unwrap();
        let last_worker = std::thread::Builder::new()
            .stack_size(96 * 1024)
            .spawn(move || {
                limit_injection_to_current_thread();
                PERSISTENT.store(true, Ordering::Relaxed);
                COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
                PRINT_ALLOCATION.store(0, Ordering::Relaxed);
                DENY_PRINT_ALLOCATION.store(1, Ordering::Relaxed);
                gate.wait();
                ACTIVE.store(true, Ordering::Relaxed);
                drop(last);
                ACTIVE.store(false, Ordering::Relaxed);
                assert_eq!(PRINT_ALLOCATION.load(Ordering::Relaxed), 0);
            })
            .unwrap();
        worker.join().unwrap();
        last_worker.join().unwrap();
        assert_eq!(triomphe::Arc::strong_count(&marker), 1);
        assert_eq!(revision.strong_count(), 1);
    }
}

#[test]
fn fixed_objects_scheme_call_retries_after_each_allocation_refusal() {
    const TEST: &str = "fixed_objects_scheme_call_retries_after_each_allocation_refusal";
    const CHILD: &str = "PARROT_SCHEME_FIXED_OBJECT_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            TEST,
            CHILD,
            &[
                "make-transcoder",
                "record-predicate",
                "condition-predicate",
                "make-record-constructor-descriptor",
                "make-variable-transformer",
                "%make-promise",
            ],
        );
        return;
    };
    let op = allocation_mode(&mode);
    let (setup, operands, check) = match op {
        "make-transcoder" => (
            "(define c (utf-8-codec))",
            "c",
            "(eq? c (transcoder-codec saved))",
        ),
        "record-predicate" => (
            "(define-record-type item (fields x)) (define t (record-type-descriptor item))",
            "t",
            "(saved (make-item 42))",
        ),
        "condition-predicate" => (
            "(define t (record-type-descriptor &message))",
            "t",
            "(saved (make-message-condition \"ok\"))",
        ),
        "make-record-constructor-descriptor" => (
            "(define-record-type item (fields x)) (define t (record-type-descriptor item))",
            "t #f #f",
            "(= (item-x ((record-constructor saved) 42)) 42)",
        ),
        "make-variable-transformer" => (
            "(define (expand form) form)",
            "expand",
            "(not (eq? saved 'old))",
        ),
        "%make-promise" => ("(define (thunk) 42)", "thunk", "(= (force saved) 42)"),
        _ => unreachable!(),
    };
    let call = if op == "%make-promise" {
        "(delay (thunk))".into()
    } else {
        format!("({op} {operands})")
    };
    check_call_recovery(
        op,
        &format!("(define saved 'old) {setup}"),
        &format!("(set! saved {call})"),
        "(eq? saved 'old)",
        check,
    );
}

#[test]
fn fixed_objects_slot_and_paged_lists_retry_after_each_call_refusal() {
    const TEST: &str = "fixed_objects_slot_and_paged_lists_retry_after_each_call_refusal";
    const CHILD: &str = "PARROT_SCHEME_SLOT_PAGE_RECOVERY";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["cons", "255", "257", "1025"]);
        return;
    };
    let kind = allocation_mode(&mode);
    if kind == "cons" {
        check_call_recovery(
            "cons",
            "(define saved #f) (define tail (list 2))",
            "(set! saved (cons 1 tail))",
            "(and (not saved) (= (car tail) 2))",
            "(and (= (car saved) 1) (eq? (cdr saved) tail))",
        );
        return;
    }
    let length: usize = kind.parse().unwrap();
    let setup = format!(
        "(define saved #f) (define src (make-vector {length} 'head)) (vector-set! src 0 'first)"
    );
    let check = format!(
        "(and (eq? (car saved) 'first) (eq? (car (cdr saved)) 'head) (= (length saved) {length}))"
    );
    check_call_recovery(
        "vector->list",
        &setup,
        "(set! saved (vector->list src))",
        "(and (not saved) (eq? (vector-ref src 0) 'first))",
        &check,
    );
}

#[test]
fn reader_buffer_bytevector_literal_statement_recovers_after_each_denial() {
    const TEST: &str = "reader_buffer_bytevector_literal_statement_recovers_after_each_denial";
    const CHILD: &str = "PARROT_SCHEME_PORT_LITERAL_FAULT";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["bytevector", "callback"]);
        return;
    };
    let target = match allocation_mode(&mode) {
        "bytevector" => "CALL %port-sequence",
        "callback" => "CALL %port-custom-peek",
        _ => unreachable!(),
    };
    let program = "(set! saved (get-datum (fresh)))";
    let setup = r##"(define saved 'old)
      (define (fresh)
        (let ((text "#vu8(0 255 42)") (position 0))
          (make-custom-textual-input-port "test"
            (lambda (out start count)
              (if (or (= count 0) (= position (string-length text))) 0
                (begin (string-set! out start (string-ref text position))
                       (set! position (+ position 1)) 1))) #f #f #f)))"##;
    let mut total = 0;
    for ordinal in 0.. {
        let mut vm = Vm::default();
        vm.eval(setup).unwrap();
        vm.start(program).unwrap();
        for _ in 0..30000 {
            if vm.debug_event().operation == target {
                break;
            }
            assert!(matches!(
                vm.run_slice(1).unwrap(),
                parrot_scheme_rust::RunState::Yielded
            ));
        }
        assert_eq!(vm.debug_event().operation, target);
        COUNT_PRINT_ALLOCATIONS.store(true, Ordering::Relaxed);
        PRINT_ALLOCATION.store(0, Ordering::Relaxed);
        FAILED_BYTES.store(0, Ordering::Relaxed);
        DENY_PRINT_ALLOCATION.store(ordinal, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Relaxed);
        let result = vm.run_slice(1);
        ACTIVE.store(false, Ordering::Relaxed);
        if ordinal == 0 {
            total = PRINT_ALLOCATION.load(Ordering::Relaxed);
            assert!(total > 0);
            result.unwrap();
            while matches!(
                vm.run_slice(64).unwrap(),
                parrot_scheme_rust::RunState::Yielded
            ) {}
        } else {
            assert!(FAILED_BYTES.load(Ordering::Relaxed) > 0);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
            assert_eq!(vm.eval("(eq? saved 'old)").unwrap().values, ["#t"]);
            vm.try_collect_garbage().unwrap();
            vm.eval(program).unwrap();
        }
        assert_eq!(
            vm.eval("(equal? saved #vu8(0 255 42))").unwrap().values,
            ["#t"]
        );
        if ordinal == total {
            break;
        }
    }
}

#[test]
fn port_return_storage_preserves_cursor_and_extractor_contents_on_refusal() {
    const TEST: &str = "port_return_storage_preserves_cursor_and_extractor_contents_on_refusal";
    const CHILD: &str = "PARROT_SCHEME_PORT_RETURN_STORAGE";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(TEST, CHILD, &["text", "bytes", "line", "long-line"]);
        return;
    };
    let mode = allocation_mode(&mode);
    if mode == "line" || mode == "long-line" {
        let width = if mode == "line" { 12 } else { 513 };
        let init = format!(
            "(define saved #f) (define text (make-string {width} #\\x)) (define p (open-string-input-port (string-append text \"\\nlast\")))"
        );
        check_call_recovery(
            "get-line",
            &init,
            "(set! saved (get-line p))",
            "(and (not saved) (= (port-position p) 0))",
            "(and (string=? text saved) (string=? (get-line p) \"last\"))",
        );
        return;
    }
    let (open, put, wanted) = if mode == "text" {
        (
            "(open-string-output-port)",
            "(put-string p \"ab\")",
            "\"ab\"",
        )
    } else {
        (
            "(open-bytevector-output-port #f)",
            "(put-bytevector p #vu8(97 98))",
            "#vu8(97 98)",
        )
    };
    let init = format!(
        "(define saved #f) (define p #f) (define fetch #f) (let-values (((port get) {open})) (set! p port) (set! fetch get)) {put}"
    );
    check_call_recovery(
        "%extract-output-port",
        &init,
        "(set! saved (fetch))",
        "(and (not saved) (= (port-position p) 2))",
        &format!("(and (equal? saved {wanted}) (= (port-position p) 0))"),
    );
}

#[test]
fn memory_port_chunk_refusal_preserves_cursor_and_destination() {
    const NAME: &str = "memory_port_chunk_refusal_preserves_cursor_and_destination";
    const CHILD: &str = "PARROT_SCHEME_MEMORY_PORT_CHUNK";
    let Ok(mode) = std::env::var(CHILD) else {
        run_allocation_children(
            NAME,
            CHILD,
            &["text", "bytes", "text-into", "bytes-into", "char", "u8"],
        );
        return;
    };
    let mode = allocation_mode(&mode);
    if mode == "char" || mode == "u8" {
        let (open, op, expected) = if mode == "char" {
            ("(open-string-input-port \"λz\")", "get-char", "#\\λ")
        } else {
            (
                "(open-bytevector-input-port #vu8(255 122))",
                "get-u8",
                "255",
            )
        };
        check_call_recovery(
            op,
            &format!("(define p {open}) (define saved #f)"),
            &format!("(set! saved ({op} p))"),
            "(and (not saved) (= (port-position p) 0))",
            &format!("(and (equal? saved {expected}) (= (port-position p) 1))"),
        );
        return;
    }
    let (source, destination, original, filled, chunk, get) = if mode.starts_with("text") {
        (
            "(open-string-input-port \"abz\")",
            "(make-string 4 #\\.)",
            "\"....\"",
            "\".ab.\"",
            "\"ab\"",
            "get-string-n",
        )
    } else {
        (
            "(open-bytevector-input-port #vu8(97 98 122))",
            "(make-bytevector 4 0)",
            "#vu8(0 0 0 0)",
            "#vu8(0 97 98 0)",
            "#vu8(97 98)",
            "get-bytevector-n",
        )
    };
    let into = mode.ends_with("-into");
    let setup = format!("(define p {source}) (define buf {destination}) (define saved #f)");
    let op = if into {
        format!("{get}!")
    } else {
        get.to_string()
    };
    let args = if into { "p buf 1 2" } else { "p 2" };
    let expected = if into { "2" } else { chunk };
    let content = if into { filled } else { original };
    check_call_recovery(
        &op,
        &setup,
        &format!("(set! saved ({op} {args}))"),
        &format!("(and (not saved) (= (port-position p) 0) (equal? buf {original}))"),
        &format!("(and (equal? saved {expected}) (= (port-position p) 2) (equal? buf {content}))"),
    );
}
