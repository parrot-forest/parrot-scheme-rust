use crate::num_bigint_ext::{BigUintExt, MagnitudeDivision, MagnitudeGcd};
use crate::{Cancellation, ErrorKind, Number, ResourceLimits, Vm, resources::ResourceBudget};
use alloc::string::String;

fn ledger(allocation: u64, work: u64) -> ResourceBudget {
    ResourceBudget::new(ResourceLimits {
        allocation_bytes: allocation,
        source_bytes: 0,
        snapshot_bytes: 0,
        work_units: work,
    })
    .unwrap()
}
#[test]
fn numeric_syntax_rejects_library_extensions_before_width_restrictions() {
    for text in [
        "1_0",
        "#xA_B",
        "1/2_0",
        "1/2|3",
        "+inf.0|3",
        "+nan.0|0",
        "1_0+2i",
        "1/2|3+2i",
        "1/2|1048576",
        "1a|1048576",
        "1e|1048576",
    ] {
        assert_eq!(
            Number::parse(text, 65536).unwrap_err().kind,
            ErrorKind::Reader,
            "{text}"
        );
        let literal = crate::Datum::String(text.into()).write();
        let mut vm = Vm::default();
        assert_eq!(
            vm.eval(&alloc::format!("(string->number {literal})"))
                .unwrap()
                .values,
            ["#f"]
        );
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
}

#[test]
fn numeric_token_limit_applies_after_candidate_detection() {
    let within = alloc::format!("{}1", "0".repeat(crate::reader::MAX_NUMERIC_TOKEN - 1));
    assert_eq!(
        Number::parse(&within, 65536).unwrap().unwrap(),
        Number::integer(1)
    );
    let over = alloc::format!("0{within}");
    assert_eq!(
        Number::parse(&over, 65536).unwrap_err().kind,
        ErrorKind::Restriction
    );
    assert!(Number::parse(&"a".repeat(65537), 65536).unwrap().is_none());
    let unknown_prefix = alloc::format!("#e#q{}", "0".repeat(crate::reader::MAX_NUMERIC_TOKEN));
    assert_eq!(
        Number::parse(&unknown_prefix, 65536).unwrap_err().kind,
        ErrorKind::Restriction
    );
}

#[test]
fn polar_components_cannot_restart_the_numeric_prefix_grammar() {
    for text in ["1@#x1", "1@#e1", "1@#i2", "1@#d+inf.0"] {
        assert_eq!(
            Number::parse(text, 65536).unwrap_err().kind,
            ErrorKind::Reader
        );
    }
    assert!(Number::parse("#x#i1@0", 65536).unwrap().is_some());
}

#[test]
fn real_components_inherit_radix_and_exactness_without_restarting_complex_syntax() {
    let mut vm = Vm::default();
    for text in ["1+0i@0", "1@2+0i", "#d1+0i+2i", "#x1@#x0"] {
        assert_eq!(
            Number::parse(text, 65536).unwrap_err().kind,
            ErrorKind::Reader
        );
        assert_eq!(
            vm.eval(&alloc::format!("(string->number \"{text}\")"))
                .unwrap()
                .values,
            ["#f"]
        );
    }
    for (text, radix, expected) in [
        ("a+bi", 16, "10+11i"),
        ("#x#eA-Fi", 10, "10-15i"),
        ("#e1e-2+3e+1i", 10, "1/100+30i"),
        ("#e0@1.5", 10, "0"),
        ("+i", 10, "0+1i"),
    ] {
        let number = Number::parse_radix(text, 65536, radix).unwrap().unwrap();
        assert_eq!(number, Number::parse(expected, 65536).unwrap().unwrap());
    }
}

#[test]
fn long_numeric_scans_can_cancel_before_the_invalid_trailing_digit() {
    for suffix in ["x", "x+2i"] {
        let text = alloc::format!("{}{suffix}", "0".repeat(1024));
        let cancelled = Cancellation::after_polls(3).0;
        let result = Number::parse_radix_with_resources(&text, 65536, 10, None, Some(&cancelled));
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(
            Number::parse(&text, 65536).unwrap_err().kind,
            ErrorKind::Reader
        );
    }
}

#[test]
fn callback_numeric_restrictions_keep_their_condition_class() {
    for (text, expected) in [
        ("#e1|1048576", "1"),
        ("#e1.1|1048576", "restriction"),
        ("#e1e30000", "restriction"),
    ] {
        let literal = crate::Datum::String(text.into()).write();
        let mut vm = Vm::new(crate::Limits {
            number_bits: 65_536,
            ..Default::default()
        })
        .unwrap();
        let result = vm.eval(&alloc::format!("(import (rnrs) (rnrs mutable-strings)) (let* ((text {literal}) (at 0) (p (make-custom-textual-input-port \"number\" (lambda (b start count) (if (= at (string-length text)) 0 (begin (string-set! b start (string-ref text at)) (set! at (+ at 1)) 1))) #f #f #f))) (guard (c ((implementation-restriction-violation? c) 'restriction) ((lexical-violation? c) 'reader)) (get-datum p)))")).unwrap();
        assert_eq!(result.values, [expected]);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }
}

#[test]
fn number_parsing_reserves_superlinear_work_and_decimal_workspace() {
    for (text, allocation, work, domain) in [
        ("7".repeat(10000), 32 << 20, 100000, "Work"),
        (String::from("#e1e18000"), 8192, 1_000_000_000, "Allocation"),
        (
            alloc::format!("#e{}.5", "7".repeat(10000)),
            32 << 20,
            100000,
            "Work",
        ),
        (String::from("#e1e18000"), 32 << 20, 100000, "Work"),
    ] {
        let budget = ledger(allocation, work);
        let error = Number::parse_radix_with_resources(
            &text,
            65536,
            10,
            Some(&budget),
            Some(&Cancellation::default()),
        )
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Resource);
        assert!(error.message.contains(domain), "{error:?}");
    }
}

#[test]
fn explicit_significand_workspace_is_reserved_only_when_rounding_is_needed() {
    for text in ["#e1.1|65536", "#e-1.1|65536"] {
        for (allocation, work, domain) in
            [(8192, 100000000, "Allocation"), (32 << 20, 150000, "Work")]
        {
            let budget = ledger(allocation, work);
            let error = Number::parse_radix_with_resources(text, 65536, 10, Some(&budget), None)
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Resource);
            assert!(error.message.contains(domain), "{text}: {error:?}");
        }
    }
    for text in [
        "#e1.5|2",
        "#e1.5|65536",
        "#e-1.5|18446744073709551616",
        "1.5|65536",
        "#e1.5|0",
        "#e0.0|65536",
    ] {
        assert!(
            Number::parse_radix_with_resources(text, 65536, 10, Some(&ledger(8192, 150000)), None)
                .unwrap()
                .is_some()
        );
    }
}
#[test]
fn formatting_reserves_before_entering_the_foreign_conversion() {
    let value = Number::Exact(num_rational::BigRational::from_integer(
        (num_bigint::BigInt::from(1) << 10000) - 1,
    ));
    let mut vm = Vm::default();
    vm.attach_budget(Some(ledger(32 << 20, 100)));
    let mut calls = 0;
    let error = crate::runtime_costs::integers(&vm, &[&value], || {
        calls += 1;
        value.write_radix(10)
    })
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Resource);
    assert!(error.message.contains("Work"));
    assert_eq!(calls, 0);
}
#[test]
fn numeric_parsing_checks_cancellation_before_conversion() {
    let cancellation = Cancellation::default();
    cancellation.cancel();
    let budget = ledger(8 << 20, 1_000_000);
    let error = Number::parse_radix_with_resources(
        "123456789",
        65536,
        10,
        Some(&budget),
        Some(&cancellation),
    )
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(budget.usage(), Default::default());
}
#[test]
fn ordinary_numeric_conversions_keep_the_same_values_under_a_budget() {
    let budget = ledger(8 << 20, 1_000_000);
    for text in ["42", "#x1234", "#e1.25", "3/7", "1+2i", "5e-324", "-0.0"] {
        let value = Number::parse_radix_with_resources(text, 65536, 10, Some(&budget), None)
            .unwrap()
            .unwrap();
        let printed = value.write();
        let reparsed = Number::parse_radix_with_resources(&printed, 65536, 10, Some(&budget), None)
            .unwrap()
            .unwrap();
        assert_eq!(printed, reparsed.write(), "{text}");
    }
}
#[test]
fn tool_reader_enforces_allocation_and_work_outside_an_engine() {
    use crate::{DatumReader, Limits};
    for (text, resources) in [
        (
            String::from("(a b c)"),
            ResourceLimits {
                allocation_bytes: 128,
                source_bytes: 128,
                snapshot_bytes: 0,
                ..Default::default()
            },
        ),
        (
            alloc::format!(";{}", " ".repeat(1000)),
            ResourceLimits {
                allocation_bytes: 1 << 20,
                source_bytes: 1 << 20,
                snapshot_bytes: 0,
                work_units: 100,
            },
        ),
    ] {
        let result = DatumReader::with_resources(
            "x",
            &text,
            Limits {
                resources,
                ..Default::default()
            },
            Cancellation::default(),
        )
        .and_then(|mut reader| reader.read_all());
        assert_eq!(result.unwrap_err().kind, ErrorKind::Resource);
    }
    assert_eq!(
        DatumReader::with_resources("next", "42", Limits::default(), Cancellation::default())
            .unwrap()
            .read_all()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(Vm::default().resources(), Default::default());
}

#[test]
fn fallible_division_reconstructs_dividend_at_word_boundaries() {
    use num_bigint::BigUint;
    use num_traits::{One, Zero};

    let mut seed = 0xd173_3ef4_63b2_119du64;
    let mut random = |width: usize| {
        let mut bytes = alloc::vec![0; width.div_ceil(8)];
        for byte in &mut bytes {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            *byte = seed as u8;
        }
        let top = (width - 1) % 8;
        let last = bytes.last_mut().unwrap();
        *last = (*last & (0xffu8 >> (7 - top))) | (1u8 << top);
        BigUint::from_bytes_le(&bytes)
    };
    for bits in [
        1, 7, 31, 32, 33, 63, 64, 65, 95, 127, 128, 129, 257, 1025, 4097,
    ] {
        for _ in 0..8 {
            let divisor = random(bits);
            let q = random(bits * 2 + 1);
            for r in [BigUint::ZERO, BigUint::one() % &divisor, &divisor - 1u32] {
                let n = &q * &divisor + &r;
                let (observed_q, observed_r) = n.try_div_rem_magnitude(&divisor).unwrap();
                assert_eq!((&observed_q, &observed_r), (&q, &r));
            }
            let (q, r) = BigUint::ZERO.try_div_rem_magnitude(&divisor).unwrap();
            assert!(q.is_zero() && r.is_zero());
            let (q, r) = divisor.clone().try_div_rem_magnitude(&divisor).unwrap();
            assert!(q.is_one() && r.is_zero());
        }
    }
}

#[test]
fn magnitude_slices_reconstruct_word_and_multiword_quotients() {
    use core::task::Poll;
    use num_bigint::BigUint;
    use num_traits::{One, Zero};

    let q = (BigUint::one() << 33001usize) + 7u32;
    for divisor in [BigUint::from(5u32), (BigUint::one() << 129usize) - 1u32] {
        let remainder = &divisor - 1u32;
        let n = &q * &divisor + &remainder;
        let mut division = MagnitudeDivision::new(n, &divisor).unwrap();
        assert!(division.advance().is_pending());
        let (actual, rest) = loop {
            if let Poll::Ready(pair) = division.advance() {
                break pair;
            }
        };
        assert_eq!((actual, rest), (q.clone(), remainder));
    }
    for (left, right) in [
        (BigUint::ZERO, q.clone()),
        (q.clone(), BigUint::ZERO),
        (BigUint::ZERO, BigUint::ZERO),
    ] {
        let mut gcd = MagnitudeGcd::new(&left, &right).unwrap();
        let expected = if left.is_zero() { right } else { left };
        assert_eq!(gcd.advance(), Poll::Ready(expected));
    }
}

#[test]
fn fallible_magnitude_shifts_match_native_word_boundaries() {
    use num_bigint::BigUint;
    for bits in [1usize, 31, 32, 33, 63, 64, 65, 127, 128, 257, 1025] {
        let n = (BigUint::ONE << bits) + (BigUint::ONE << (bits / 2)) + 1u32;
        for shift in [
            0i64,
            1,
            31,
            32,
            33,
            63,
            64,
            65,
            bits as i64,
            bits as i64 + 1,
        ] {
            assert_eq!(n.try_shift_magnitude(shift).unwrap(), &n << shift as usize);
            assert_eq!(n.try_shift_magnitude(-shift).unwrap(), &n >> shift as usize);
            assert_eq!(
                BigUint::ZERO.try_shift_magnitude(shift).unwrap(),
                BigUint::ZERO
            );
        }
        assert_eq!(n.try_shift_magnitude(i64::MIN).unwrap(), BigUint::ZERO);
    }
}

#[test]
fn exact_binary64_components_match_the_reference_at_every_exponent() {
    use num_rational::BigRational;
    for exponent in 0..0x7ffu64 {
        for fraction in [0, 1, 0x0005_5555_5555_5555, 0x000f_ffff_ffff_ffff] {
            for sign in [0, 1u64 << 63] {
                let value = f64::from_bits(sign | exponent << 52 | fraction);
                let result = crate::decimal::exact_binary64(value).unwrap();
                let Number::Exact(rational) = result else {
                    panic!("expected exact result")
                };
                let expected = BigRational::from_float(value).unwrap();
                assert_eq!(
                    (rational.numer(), rational.denom()),
                    (expected.numer(), expected.denom())
                );
            }
        }
    }
    for value in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(
            crate::decimal::exact_binary64(value).unwrap_err().kind,
            ErrorKind::Restriction
        );
    }
}

#[test]
fn numeric_component_views_borrow_wide_operands_and_preserve_signed_zero() {
    let wide = num_bigint::BigInt::from(1) << 4096usize;
    let real = Number::Exact(num_rational::BigRational::from_integer(wide));
    let (r, i) = real.parts();
    assert!(core::ptr::eq(r, &real));
    assert!(i.is_exact() && i.is_zero());

    let n = Number::rectangular(real, Number::integer(-3)).unwrap();
    let Number::Complex(stored) = &n else {
        panic!("expected complex")
    };
    let (r, i) = n.parts();
    assert!(core::ptr::eq(r, &stored.0) && core::ptr::eq(i, &stored.1));

    let signed = Number::rectangular(Number::Inexact(1.0), Number::Inexact(-0.0)).unwrap();
    assert_eq!(signed.parts().1.as_f64().to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn exact_complex_sqrt_rounds_both_wide_components_like_the_jvm() {
    let mut vm = Vm::default();
    let result = vm.eval("(sqrt 12554203470773361527671578846415332832204710888928069025795+12554203470773361527671578846415332832204710888928069025793i)").unwrap();
    assert_eq!(
        result.values,
        ["1.2310265692488614E29+5.099079006245004E28i"]
    );
}
