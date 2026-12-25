use crate::{
    Datum, DatumReader, Limits, Number, Vm,
    heap::{Object, Value},
    read_one,
};
use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use num_bigint::BigInt;
use num_rational::BigRational;

#[test]
fn read_one_requires_exactly_one_datum_without_changing_read_semantics() {
    let limits = Limits::default();
    assert_eq!(
        read_one("  42 ; trailing comment\n", &limits).unwrap(),
        Datum::Number(Number::Exact(BigRational::from_integer(BigInt::from(42))))
    );
    assert!(read_one("", &limits).is_err());
    assert!(read_one("1 2", &limits).is_err());
}

#[test]
fn write_to_matches_write_for_nested_unicode_data() {
    let datum = Datum::Vector(vec![Datum::String("中😀".into()), Datum::symbol("a b")]);
    let expected = datum.write();
    let mut actual = String::new();
    datum
        .write_to(&mut |character| {
            actual.push(character);
            Ok(())
        })
        .unwrap();
    assert_eq!(actual, expected);
}

const SYMBOLS: &[&str] = &[
    "a",
    "Foo",
    "FOO",
    "+",
    "-",
    "...",
    "->",
    "->-",
    "->0",
    ".",
    "1",
    "#t",
    "1+2i",
    "a b",
    "a'b",
    "a;b",
    "a#b",
    "a|b",
    "\0",
    "\n",
    "\u{85}",
    "\u{2028}",
    "\u{2029}",
    "😀",
    "\u{301}a",
    "\u{e000}",
    "\\x31;",
    "\u{ffff}",
    "\u{10ffff}",
];
struct Random(u64);
impl Random {
    fn seed(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        self.0
    }
    fn long(&mut self) -> u64 {
        let mut z = self.seed();
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn int(&mut self) -> u32 {
        let mut z = self.seed();
        z = (z ^ (z >> 33)).wrapping_mul(0x62a9d9ed799705f5);
        ((z ^ (z >> 28)).wrapping_mul(0xcb24d0a5c88c35b3) >> 32) as u32
    }
    fn bound(&mut self, bound: u32) -> u32 {
        let mut r = self.int();
        if bound.is_power_of_two() {
            return r & (bound - 1);
        }
        loop {
            let positive = r >> 1;
            let result = positive % bound;
            if positive.wrapping_add(bound - 1).wrapping_sub(result) as i32 >= 0 {
                return result;
            }
            r = self.int();
        }
    }
    fn scalar(&mut self) -> char {
        let n = self.bound(0x110000 - 0x800);
        char::from_u32(if n < 0xd800 { n } else { n + 0x800 }).unwrap()
    }
    fn value(&mut self, depth: u32) -> Datum {
        match self.bound(if depth == 0 { 8 } else { 12 }) {
            0 => Datum::Boolean((self.int() as i32) < 0),
            1 => {
                let n = BigInt::from(self.long() as i64);
                let shift = self.bound(256);
                Datum::Number(Number::Exact(BigRational::from_integer(
                    n << shift as usize,
                )))
            }
            2 => {
                let n = BigInt::from(self.long() as i64);
                let d = BigInt::from((self.long() as i64) | 1);
                Datum::Number(Number::Exact(BigRational::new(n, d)))
            }
            3 => Datum::Number(Number::Inexact(f64::from_bits(self.long()))),
            4 => {
                let re = Number::Inexact(f64::from_bits(self.long()));
                let im = Number::Inexact(f64::from_bits(self.long()));
                Datum::Number(Number::rectangular(re, im).unwrap())
            }
            5 => Datum::Character(self.scalar()),
            6 => Datum::Symbol(SYMBOLS[self.bound(SYMBOLS.len() as u32) as usize].into()),
            7 => {
                let count = self.bound(6);
                Datum::String((0..count).map(|_| self.scalar()).collect())
            }
            8 => {
                let count = self.bound(5);
                Datum::Vector((0..count).map(|_| self.value(depth - 1)).collect())
            }
            9 => {
                let count = self.bound(8);
                Datum::Bytevector((0..count).map(|_| self.bound(256) as u8).collect())
            }
            10 => {
                let car = self.value(depth - 1);
                let cdr = self.value(depth - 1);
                Datum::List(vec![car], Some(Box::new(cdr)))
            }
            _ => {
                let count = self.bound(5);
                Datum::list((0..count).map(|_| self.value(depth - 1)).collect())
            }
        }
    }
}
fn corpus() -> Vec<Datum> {
    let mut out = vec![
        Datum::list(vec![]),
        Datum::Boolean(true),
        Datum::Boolean(false),
    ];
    out.extend(SYMBOLS.iter().map(|s| Datum::Symbol((*s).into())));
    for cp in [
        0, 9, 10, 13, 0x85, 0x2028, 0x2029, 0xd7ff, 0xe000, 0xffff, 0x10000, 0x10ffff,
    ] {
        let c = char::from_u32(cp).unwrap();
        out.push(Datum::Character(c));
        out.push(Datum::String(format!("a{c}z")));
    }
    out.extend(
        [
            0.0,
            -0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MAX,
            1e23,
        ]
        .map(|n| Datum::Number(Number::Inexact(n))),
    );
    let mut random = Random(0x646174756d);
    out.extend((0..384).map(|_| random.value(3)));
    out
}
fn same_number(expected: &Number, actual: &Number) {
    match (expected, actual) {
        (Number::Inexact(a), Number::Inexact(b)) if a.is_nan() => assert!(b.is_nan()),
        (Number::Inexact(a), Number::Inexact(b)) => assert_eq!(a.to_bits(), b.to_bits()),
        (Number::Exact(a), Number::Exact(b)) => assert_eq!(a, b),
        (Number::Complex(a), Number::Complex(b)) => {
            same_number(&a.0, &b.0);
            same_number(&a.1, &b.1);
        }
        _ => panic!("number type changed: {expected:?} -> {actual:?}"),
    }
}
fn same(vm: &Vm, expected: &Value, actual: &Value) {
    match (vm.heap.get(expected), vm.heap.get(actual)) {
        (Ok(Object::Number(a)), Ok(Object::Number(b))) => same_number(a, b),
        (Ok(Object::String(a, _)), Ok(Object::String(b, mutable))) => {
            assert!(*mutable);
            assert_eq!(a, b);
        }
        (Ok(Object::Bytevector(a, _)), Ok(Object::Bytevector(b, mutable))) => {
            assert!(*mutable);
            assert_eq!(a, b);
        }
        (Ok(Object::Pair(ac, ad, _)), Ok(Object::Pair(bc, bd, mutable))) => {
            assert!(*mutable);
            same(vm, ac, bc);
            same(vm, ad, bd);
        }
        (Ok(Object::Vector(a, _)), Ok(Object::Vector(b, mutable))) => {
            assert!(*mutable);
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(b) {
                same(vm, a, b);
            }
        }
        (Err(_), Err(_)) => assert_eq!(expected, actual),
        _ => panic!("datum type changed: {expected:?} -> {actual:?}"),
    }
}
#[test]
fn generated_acyclic_data_round_trip_through_source_without_type_or_bit_changes() {
    let mut vm = Vm::default();
    for datum in corpus() {
        let text = datum.write();
        let mut reader = DatumReader::new("generated.ss", &text, Limits::default()).unwrap();
        let parsed = reader.read_next().expect(&text).unwrap();
        assert!(reader.read_next().unwrap().is_none(), "{text}");
        let expected = vm.import_value(&datum, true).unwrap();
        let actual = vm.import_value(&parsed.value, true).unwrap();
        same(
            &vm,
            &vm.roots.get(&expected).unwrap(),
            &vm.roots.get(&actual).unwrap(),
        );
        assert_eq!(parsed.value.write(), text);
    }
}
#[test]
fn ordinary_and_one_scalar_ports_read_the_whole_generated_stream_and_keep_mutability() {
    let values = corpus();
    let mut stream = String::new();
    for (i, datum) in values.iter().enumerate() {
        stream.push_str(if i % 2 == 0 {
            "#|outer #|inner|#|# #;ignored "
        } else {
            ";line\r\u{85}"
        });
        stream.push_str(&datum.write());
        stream.push('\n');
    }
    let literal = Datum::String(stream).write();
    for custom in [false, true] {
        let p = if custom {
            "(make-custom-textual-input-port \"one-scalar\" (lambda (buffer start count) (let ((n (get-string-n! input buffer start (min count 1)))) (if (eof-object? n) 0 n))) #f #f #f)"
        } else {
            "input"
        };
        let mut vm = Vm::default();
        let result=vm.eval(&format!("(import (rnrs)) (define input (open-string-input-port {literal})) (define p {p}) (let loop ((values '())) (let ((next (read p))) (if (eof-object? next) (list->vector (reverse values)) (loop (cons next values)))))")).unwrap();
        let actual = vm.roots.get(&result.objects[0]).unwrap();
        let expected = vm
            .import_value(&Datum::Vector(values.clone()), true)
            .unwrap();
        same(&vm, &vm.roots.get(&expected).unwrap(), &actual);
    }
}
#[test]
fn every_ascii_character_and_seeded_unicode_symbols_keep_their_names_and_types() {
    let mut names = Vec::new();
    for cp in 0..128 {
        let c = char::from_u32(cp).unwrap();
        names.extend([c.to_string(), format!("a{c}b"), format!("->{c}")]);
    }
    let mut random = Random(0x73796d626f6c);
    names.extend((0..1024).map(|_| random.scalar().to_string()));
    for name in names {
        let printed = Datum::Symbol(name.clone()).write();
        let datum = DatumReader::new("symbol.ss", &printed, Limits::default())
            .unwrap()
            .read_next()
            .expect(&printed)
            .unwrap();
        assert_eq!(datum.value, Datum::Symbol(name), "{printed}");
    }
}
#[test]
fn write_and_put_datum_escape_physical_line_separators_but_display_keeps_text() {
    let mut vm = Vm::default();
    let result=vm.eval("(import (rnrs)) (let ((text (string #\\x2028 #\\x2029 #\\x85 #\\return #\\linefeed))) (vector (call-with-string-output-port (lambda (p) (write text p))) (call-with-string-output-port (lambda (p) (put-datum p text))) (call-with-string-output-port (lambda (p) (display text p)))))").unwrap();
    assert_eq!(
        vm.export_value(&result.objects[0]).unwrap(),
        Datum::Vector(vec![
            Datum::String("\"\\x2028;\u{2029}\\x85;\\r\\n\"".into()),
            Datum::String("\"\\x2028;\u{2029}\\x85;\\r\\n\"".into()),
            Datum::String("\u{2028}\u{2029}\u{85}\r\n".into())
        ])
    );
}
