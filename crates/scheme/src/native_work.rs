mod retirement;
pub(crate) use retirement::vector as retire_vector;

use crate::{Error, ErrorKind, Number, Result, Vm};
use alloc::{vec::IntoIter, vec::Vec};
use num_bigint::{BigInt, BigUint, Sign};
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

pub(crate) enum WorkResult {
    Value(crate::heap::Value),
    Values(crate::vm::Bundle),
    Raise(crate::heap::Value),
    RaiseCoded(crate::heap::Value, ErrorKind),
    Invoke(crate::heap::Value, crate::vm::Bundle),
}

impl WorkResult {
    pub(crate) fn into_action(self) -> Result<crate::primitives::Action> {
        use crate::primitives::Action;
        Ok(match self {
            Self::Value(v) => return Action::return_values([v]),
            Self::Values(values) => Action::Return(values),
            Self::Raise(condition) => Action::Raise(condition, false),
            Self::RaiseCoded(condition, kind) => Action::RaiseCoded(condition, kind),
            Self::Invoke(proc, args) => Action::Apply(proc, args),
        })
    }
}

pub(crate) enum PendingWork {
    ChunkJoin(crate::custom_join::ChunkJoin),
    Numeric(alloc::boxed::Box<NativeWork>),
    DecimalText(crate::number_text::DecimalText),
    RadixText(crate::number_text::RadixText),
    Container(crate::container_fill::ContainerFill),
    MemoryLine(crate::ports::MemoryLine),
    CommandLine(crate::programs::CommandLine),
    SequenceList(crate::primitives::sequence_list::SequenceList),
    ListIndex(crate::primitives::list_index::ListIndex),
    ListSearch(crate::primitives::list_search::ListSearch),
    ListShape(crate::primitives::list_shape::ListShape),
    ListCopy(crate::primitives::list_copy::ListCopy),
    ListAppend(crate::primitives::list_append::ListAppend),
    ListApply(crate::primitives::list_apply::ListApply),
    Record(crate::records::RecordWork),
    NumericComparison(crate::primitives::numeric_comparison::NumericComparison),
    Extrema(crate::primitives::extrema::Extrema),
    StringComparison(crate::primitives::string_comparison::StringComparison),
    TextHash(crate::hashtables::TextHash),
    TableSnapshot(crate::hashtables::Snapshot),
    TableEdit(crate::hashtables::Edit),
    EnumConstruct(crate::enumerations::Construct),
    EnumSearch(crate::enumerations::Search),
    CharacterComparison(crate::primitives::character_comparison::CharacterComparison),
    ScalarEquality(crate::primitives::scalar_equality::ScalarEquality),
    StructuralEquality(crate::primitives::structural_equality::StructuralEquality),
    StringCopy(crate::primitives::string_copy::StringCopy),
    Failure(crate::primitives::failure_condition::FailureCondition),
    Uncaught(alloc::boxed::Box<crate::vm::UncaughtMessage>),
    SymbolText(crate::primitives::symbol_text::SymbolText),
    SymbolSpelling(crate::primitives::symbol_text::SymbolSpelling),
    StringConstructor(crate::primitives::string_constructor::StringConstructor),
    StringAppend(crate::primitives::string_append::StringAppend),
    BytevectorEqual(crate::bytevectors::BytevectorEqual),
    BytevectorCopy(crate::primitives::bytevector_copy::BytevectorCopy),
    ListConversion(crate::primitives::list_conversion::ListConversion),
    IntegerListBytes(crate::bytevectors::IntegerListBytes),
    Utf(crate::bytevectors::UtfConversion),
    Casing(crate::unicode::Casing),
    Normalization(crate::unicode::Normalization),
}

impl PendingWork {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::ChunkJoin(_) => "%custom-join",
            Self::Numeric(work) => work.name(),
            Self::DecimalText(_) | Self::RadixText(_) => "number->string",
            Self::Container(work) => work.name(),
            Self::MemoryLine(_) => "get-line",
            Self::CommandLine(_) => "command-line",
            Self::SequenceList(work) => work.name(),
            Self::ListIndex(work) => work.name(),
            Self::ListSearch(work) => work.name(),
            Self::ListShape(work) => work.name(),
            Self::ListCopy(work) => work.name(),
            Self::ListAppend(_) => "append",
            Self::ListApply(_) => "apply",
            Self::Record(work) => work.name(),
            Self::NumericComparison(work) => work.name(),
            Self::Extrema(work) => work.name,
            Self::StringComparison(work) => work.name,
            Self::TextHash(work) => work.name,
            Self::TableSnapshot(work) => work.name(),
            Self::TableEdit(work) => work.name(),
            Self::EnumConstruct(_) => "%enum-create",
            Self::EnumSearch(work) => work.name,
            Self::CharacterComparison(work) => work.name,
            Self::ScalarEquality(work) => work.name,
            Self::StructuralEquality(_) => "equal?",
            Self::StringCopy(work) => work.name,
            Self::Failure(work) => work.name,
            Self::Uncaught(_) => "raise",
            Self::SymbolText(_) => "symbol->string",
            Self::SymbolSpelling(_) => "string->symbol",
            Self::StringConstructor(_) => "string",
            Self::StringAppend(_) => "string-append",
            Self::BytevectorEqual(_) => "bytevector=?",
            Self::BytevectorCopy(_) => "bytevector-copy",
            Self::ListConversion(work) => work.name(),
            Self::IntegerListBytes(work) => work.name(),
            Self::Utf(work) => work.name(),
            Self::Casing(work) => work.name(),
            Self::Normalization(work) => work.name(),
        }
    }

    pub(crate) fn advance(
        &mut self,
        vm: &mut Vm,
        prepared_failure: &mut Option<alloc::string::String>,
    ) -> Result<Option<WorkResult>> {
        let value = match self {
            Self::Failure(work) => return Ok(work.advance(vm)?.map(WorkResult::Raise)),
            Self::Uncaught(work) => return work.advance(vm, prepared_failure).map(|()| None),
            Self::ListApply(work) => {
                return Ok(work
                    .advance(vm)?
                    .map(|(proc, args)| WorkResult::Invoke(proc, args)));
            }
            Self::ChunkJoin(work) => work.advance(vm),
            Self::Record(work) => return Ok(work.advance(vm)?.map(WorkResult::Values)),
            Self::Numeric(work) => work.advance(vm)?.map(|n| vm.num(n)).transpose(),
            Self::DecimalText(work) => work.advance(vm),
            Self::RadixText(work) => work.advance(vm),
            Self::Container(work) => work.advance(vm),
            Self::MemoryLine(work) => return work.advance(vm),
            Self::CommandLine(work) => work.advance(vm),
            Self::SequenceList(work) => work.advance(vm),
            Self::ListIndex(work) => work.advance(vm),
            Self::ListSearch(work) => work.advance(vm),
            Self::ListShape(work) => work.advance(vm),
            Self::ListCopy(work) => work.advance(vm),
            Self::ListAppend(work) => work.advance(vm),
            Self::NumericComparison(work) => work.advance(vm),
            Self::Extrema(work) => work.advance(vm),
            Self::StringComparison(work) => work.advance(vm),
            Self::TextHash(work) => work.advance(vm),
            Self::TableSnapshot(work) => work.advance(vm),
            Self::TableEdit(work) => return Ok(work.advance(vm)?.map(WorkResult::Values)),
            Self::EnumConstruct(work) => work.advance(vm),
            Self::EnumSearch(work) => work.advance(vm),
            Self::CharacterComparison(work) => work.advance(vm),
            Self::ScalarEquality(work) => work.advance(vm),
            Self::StructuralEquality(work) => work.advance(vm),
            Self::StringCopy(work) => work.advance(vm),
            Self::SymbolText(work) => work.advance(vm),
            Self::SymbolSpelling(work) => work.advance(vm),
            Self::StringConstructor(work) => work.advance(vm),
            Self::StringAppend(work) => work.advance(vm),
            Self::BytevectorEqual(work) => work.advance(vm),
            Self::BytevectorCopy(work) => work.advance(vm),
            Self::ListConversion(work) => work.advance(vm),
            Self::IntegerListBytes(work) => work.advance(vm),
            Self::Utf(work) => work.advance(vm),
            Self::Casing(work) => work.advance(vm),
            Self::Normalization(work) => work.advance(vm),
        }?;
        Ok(value.map(WorkResult::Value))
    }

    #[cfg(test)]
    pub(crate) fn roots(
        &self,
        roots: &mut impl crate::gc_work::TraceSink<crate::heap::Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        let mut offset = 0;
        loop {
            scan.checkpoint()?;
            if self.roots_step(&mut offset, roots, 64, None)? {
                return Ok(());
            }
        }
    }

    /// The work is frozen while its roots are enumerated. On mutation or any
    /// failure, the VM must discard the whole root plan and restart at zero.
    pub(crate) fn roots_step<T: crate::gc_work::TraceSink<crate::heap::Value>>(
        &self,
        offset: &mut usize,
        roots: &mut T,
        limit: usize,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<bool> {
        roots.check()?;
        if let Some(token) = cancellation {
            token.check()?;
        }
        let mut page = crate::gc_work::RootPage::new(roots, *offset, limit);
        self.root_page(&mut page);
        let mut next = *offset;
        let complete = page.finish(&mut next);
        roots.check()?;
        *offset = next;
        Ok(complete)
    }

    fn root_page<T: crate::gc_work::TraceSink<crate::heap::Value>>(
        &self,
        page: &mut crate::gc_work::RootPage<'_, T>,
    ) {
        use crate::gc_work::TraceSink;
        match self {
            Self::ChunkJoin(work) => work.roots(page),
            Self::Container(work) => work.roots(page),
            Self::MemoryLine(work) => page.push(work.port.clone()),
            Self::CommandLine(work) => work.roots(page),
            Self::SequenceList(work) => work.roots(page),
            Self::ListIndex(work) => work.roots(page),
            Self::ListSearch(work) => work.root_page(page),
            Self::ListShape(work) => work.roots(page),
            Self::ListCopy(work) => work.root_page(page),
            Self::ListAppend(work) => work.root_page(page),
            Self::ListApply(work) => work.root_page(page),
            Self::Record(work) => work.root_page(page),
            Self::NumericComparison(work) => work.root_page(page),
            Self::Extrema(work) => page.slice(&work.args),
            Self::StringComparison(work) => page.slice(&work.args),
            Self::TextHash(work) => page.push(work.input.clone()),
            Self::TableSnapshot(work) => page.push(work.input.clone()),
            Self::TableEdit(work) => page.slice(&work.args),
            Self::EnumConstruct(work) => page.slice(&work.roots),
            Self::EnumSearch(work) => page.slice(&work.args),
            Self::CharacterComparison(work) => page.slice(work.remaining.as_slice()),
            Self::ScalarEquality(work) => page.slice(&work.args),
            Self::StructuralEquality(work) => work.root_page(page),
            Self::BytevectorEqual(work) => work.roots(page),
            Self::BytevectorCopy(work) => page.push(work.source.clone()),
            Self::StringCopy(work) => page.push(work.source.clone()),
            Self::Failure(work) => work.root_page(page),
            Self::Uncaught(work) => page.push(work.condition.clone()),
            Self::SymbolSpelling(work) => page.push(work.source.clone()),
            Self::SymbolText(_) => {}
            Self::StringConstructor(work) => page.slice(work.remaining.as_slice()),
            Self::StringAppend(work) => page.slice(&work.inputs),
            Self::ListConversion(work) => work.roots(page),
            Self::IntegerListBytes(work) => work.roots(page),
            Self::Utf(work) => page.push(work.input.clone()),
            Self::Casing(work) => page.push(work.input.clone()),
            Self::Normalization(work) => page.push(work.input.clone()),
            Self::Numeric(_) => {}
            Self::RadixText(work) => page.push(work.source.clone()),
            Self::DecimalText(work) => {
                if let Some(source) = work.root() {
                    page.push(source.clone());
                }
            }
        }
    }

    #[cfg(test)]
    fn reference_roots(
        &self,
        roots: &mut impl crate::gc_work::TraceSink<crate::heap::Value>,
        scan: &mut crate::gc_work::RootScan<'_>,
    ) -> Result<()> {
        match self {
            Self::ChunkJoin(work) => work.roots(roots),
            Self::Container(work) => work.roots(roots),
            Self::MemoryLine(work) => roots.push(work.port.clone()),
            Self::CommandLine(work) => work.roots(roots),
            Self::SequenceList(work) => work.roots(roots),
            Self::ListIndex(work) => work.roots(roots),
            Self::ListSearch(work) => work.roots(roots, scan)?,
            Self::ListShape(work) => work.roots(roots),
            Self::ListCopy(work) => work.roots(roots, scan)?,
            Self::ListAppend(work) => work.roots(roots, scan)?,
            Self::ListApply(work) => work.roots(roots, scan)?,
            Self::Record(work) => work.roots(roots, scan)?,
            Self::NumericComparison(work) => work.roots(roots, scan)?,
            Self::Extrema(work) => scan.copy(roots, &work.args)?,
            Self::StringComparison(work) => scan.copy(roots, &work.args)?,
            Self::TextHash(work) => roots.push(work.input.clone()),
            Self::TableSnapshot(work) => roots.push(work.input.clone()),
            Self::TableEdit(work) => scan.copy(roots, &work.args)?,
            Self::EnumConstruct(work) => scan.copy(roots, &work.roots)?,
            Self::EnumSearch(work) => scan.copy(roots, &work.args)?,
            Self::CharacterComparison(work) => scan.copy(roots, work.remaining.as_slice())?,
            Self::ScalarEquality(work) => scan.copy(roots, &work.args)?,
            Self::StructuralEquality(work) => work.roots(roots, scan)?,
            Self::BytevectorEqual(work) => work.roots(roots),
            Self::BytevectorCopy(work) => roots.push(work.source.clone()),
            Self::StringCopy(work) => roots.push(work.source.clone()),
            Self::Failure(work) => work.roots(roots, scan)?,
            Self::Uncaught(work) => roots.push(work.condition.clone()),
            Self::SymbolSpelling(work) => roots.push(work.source.clone()),
            Self::SymbolText(_) => {}
            Self::StringConstructor(work) => scan.copy(roots, work.remaining.as_slice())?,
            Self::StringAppend(work) => scan.copy(roots, &work.inputs)?,
            Self::ListConversion(work) => work.roots(roots),
            Self::IntegerListBytes(work) => work.roots(roots),
            Self::Utf(work) => roots.push(work.input.clone()),
            Self::Casing(work) => roots.push(work.input.clone()),
            Self::Normalization(work) => roots.push(work.input.clone()),
            Self::Numeric(_) => {}
            Self::RadixText(work) => roots.push(work.source.clone()),
            Self::DecimalText(work) => {
                if let Some(source) = work.root() {
                    roots.push(source.clone());
                }
            }
        }
        Ok(())
    }
}

pub(crate) enum NativeWork {
    Angle(crate::angle_work::AngleWork),
    ExactRounding(crate::numeric::rounding::ExactRounding),
    Power(crate::power_work::ExactPower),
    Rationalize(Rationalize),
    IntegerFold(IntegerFold),
    ArithmeticFold(ArithmeticFold),
    ReverseField(crate::integers::ReverseField),
    BitCount(crate::integers::BitCount),
    FirstBit(crate::integers::FirstBit),
}

impl NativeWork {
    pub(crate) fn take_unpublished_operands(
        &mut self,
    ) -> Option<crate::numeric::operands::RetiredOperands> {
        use crate::numeric::operands::RetiredOperands;
        match self {
            Self::ArithmeticFold(work) => Some(RetiredOperands::Numbers(core::mem::replace(
                &mut work.inputs,
                Vec::new().into_iter(),
            ))),
            Self::IntegerFold(work) => Some(RetiredOperands::Numbers(core::mem::replace(
                &mut work.inputs,
                Vec::new().into_iter(),
            ))),
            Self::Rationalize(work) => Some(RetiredOperands::Integers(
                core::mem::take(&mut work.prefix).into_iter(),
            )),
            _ => None,
        }
    }
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Angle(work) => work.name(),
            Self::Power(_) => "expt",
            Self::ExactRounding(work) => work.name(),
            Self::ReverseField(_) => "bitwise-reverse-bit-field",
            Self::BitCount(_) => "bitwise-bit-count",
            Self::FirstBit(work) => work.name(),
            Self::Rationalize(_) => "rationalize",
            Self::ArithmeticFold(work) => match work.op {
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                _ => unreachable!("validated arithmetic operation"),
            },
            Self::IntegerFold(work) => {
                if work.lcm {
                    "lcm"
                } else {
                    "gcd"
                }
            }
        }
    }

    pub(crate) fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        match self {
            Self::Angle(work) => work.advance(vm),
            Self::Power(work) => work.advance(vm),
            Self::ExactRounding(work) => work.advance(vm),
            Self::ReverseField(work) => work.advance(vm),
            Self::BitCount(work) => work.advance(vm),
            Self::FirstBit(work) => work.advance(vm),
            Self::Rationalize(work) => work.advance(vm),
            Self::IntegerFold(work) => work.advance(vm),
            Self::ArithmeticFold(work) => work.advance(vm),
        }
    }

    pub(crate) fn finish(mut self, vm: &Vm) -> Result<Number> {
        loop {
            if let Some(value) = self.advance(vm)? {
                return Ok(value);
            }
        }
    }
}

pub(crate) struct ArithmeticFold {
    inputs: IntoIter<Number>,
    result: Number,
    op: char,
    reduction: Option<BinaryGcd>,
    complete: bool,
}

// Both remainders are odd. After each subtraction all factors of two can
// be removed without changing their common odd divisor.
struct BinaryGcd {
    left: BigUint,
    right: BigUint,
    shared_shift: u64,
}

impl BinaryGcd {
    fn new(left: &BigInt, right: &BigInt) -> Self {
        let left_shift = left.trailing_zeros().expect("nonzero dividend");
        let right_shift = right.trailing_zeros().expect("nonzero divisor");
        Self {
            left: left.magnitude() >> left_shift,
            right: right.magnitude() >> right_shift,
            shared_shift: left_shift.min(right_shift),
        }
    }

    fn advance(&mut self) -> Option<BigInt> {
        for _ in 0..32 {
            match self.left.cmp(&self.right) {
                core::cmp::Ordering::Equal => {
                    let common = core::mem::take(&mut self.left) << self.shared_shift;
                    return Some(BigInt::from(common));
                }
                core::cmp::Ordering::Greater => core::mem::swap(&mut self.left, &mut self.right),
                core::cmp::Ordering::Less => {}
            }
            self.right -= &self.left;
            self.right >>= self.right.trailing_zeros().expect("positive difference");
        }
        None
    }
}

impl ArithmeticFold {
    pub(crate) fn wide_integer(value: &Number) -> bool {
        matches!(value, Number::Exact(r) if r.is_integer() && r.numer().bits() >= 2048)
    }

    pub(crate) fn new(result: Number, inputs: Vec<Number>, op: char) -> Self {
        Self {
            inputs: inputs.into_iter(),
            result,
            op,
            reduction: None,
            complete: false,
        }
    }
    fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        vm.charge_work(0)?;
        if self.complete {
            return Err(Error::try_message(
                ErrorKind::State,
                "Arithmetic fold already completed",
            ));
        }
        if let Some(reduction) = &mut self.reduction {
            if let Some(mut common) = reduction.advance() {
                let next = self.inputs.next().expect("active divisor");
                let denominator = next.integer_ref()?;
                if denominator.sign() == Sign::Minus {
                    common = -common;
                }
                let quotient = BigRational::new_raw(
                    self.result.integer_ref()? / &common,
                    denominator / &common,
                );
                self.result = Number::Exact(quotient).bounded(vm.limits.exact_bits())?;
                self.reduction = None;
            }
            return Ok(None);
        }
        if let Some(next) = self.inputs.as_slice().first() {
            if self.op == '/' && Self::wide_integer(&self.result) && Self::wide_integer(next) {
                self.reduction = Some(crate::runtime_costs::integers(
                    vm,
                    &[&self.result, next],
                    || {
                        Ok(BinaryGcd::new(
                            self.result.integer_ref()?,
                            next.integer_ref()?,
                        ))
                    },
                )?);
                return Ok(None);
            }
            let next = self.inputs.next().expect("remaining arithmetic operand");
            self.result = crate::runtime_costs::integers(vm, &[&self.result, &next], || {
                self.result
                    .calculate(&next, self.op, vm.limits.exact_bits())
            })?;
            return Ok(None);
        }
        self.complete = true;
        Ok(Some(core::mem::replace(
            &mut self.result,
            Number::integer(0),
        )))
    }
}

pub(crate) struct IntegerFold {
    inputs: IntoIter<Number>,
    selected: BigInt,
    current: Option<BigInt>,
    a: BigInt,
    b: BigInt,
    lcm: bool,
    approx: bool,
    complete: bool,
}

impl IntegerFold {
    pub(crate) fn new(inputs: Vec<Number>, lcm: bool) -> Self {
        Self {
            inputs: inputs.into_iter(),
            selected: if lcm { BigInt::one() } else { BigInt::zero() },
            current: None,
            a: BigInt::zero(),
            b: BigInt::zero(),
            lcm,
            approx: false,
            complete: false,
        }
    }

    fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        vm.charge_work(0)?;
        if self.complete {
            return Err(Error::try_message(
                ErrorKind::State,
                "Integer fold work already completed",
            ));
        }
        if self.current.is_none() {
            let Some(n) = self.inputs.next() else {
                let value = core::mem::replace(&mut self.selected, BigInt::zero());
                self.complete = true;
                return Ok(Some(crate::numeric::inexact(
                    BigRational::from_integer(value),
                    self.approx,
                )));
            };
            self.approx |= matches!(n, Number::Inexact(_));
            let n = crate::runtime_costs::integers(vm, &[&n], || crate::numeric::exact(&n))?;
            if !n.is_integer() {
                return Err(Error::try_message(ErrorKind::Type, "Expected integer"));
            }
            let n = n.to_integer();
            (self.a, self.b) = crate::runtime_costs::bigints(vm, &[&self.selected, &n], || {
                Ok((self.selected.clone(), n.clone()))
            })?;
            self.current = Some(n);
            return Ok(None);
        }
        if !self.b.is_zero() {
            let r =
                crate::runtime_costs::bigints(vm, &[&self.a, &self.b], || Ok(&self.a % &self.b))?;
            self.a = core::mem::replace(&mut self.b, r);
            return Ok(None);
        }
        let g = core::mem::replace(&mut self.a, BigInt::zero()).abs();
        let n = self.current.take().expect("active integer fold");
        self.selected = if !self.lcm || g.is_zero() {
            g
        } else {
            crate::runtime_costs::bigints(vm, &[&self.selected, &g, &n], || {
                Ok(((&self.selected / &g) * &n).abs())
            })?
        };
        Ok(None)
    }
}

enum RationalizeStage {
    Explore,
    Reconstruct,
    Complete,
}

pub(crate) struct Rationalize {
    lo: BigRational,
    hi: BigRational,
    prefix: Vec<BigInt>,
    result: BigRational,
    stage: RationalizeStage,
    negative: bool,
    approx: bool,
    special: Option<Number>,
}

impl Rationalize {
    pub(crate) fn new(vm: &Vm, x: &Number, t: &Number) -> Result<Self> {
        let approx = matches!(x, Number::Inexact(_)) || matches!(t, Number::Inexact(_));
        let special_x = matches!(x, Number::Inexact(n) if !n.is_finite());
        let special_t = matches!(t, Number::Inexact(n) if !n.is_finite());
        let mut work = Self {
            lo: BigRational::zero(),
            hi: BigRational::zero(),
            prefix: Vec::new(),
            result: BigRational::zero(),
            stage: RationalizeStage::Reconstruct,
            negative: false,
            approx,
            special: None,
        };
        if special_x || special_t {
            work.special = Some(Number::Inexact(
                if matches!(x, Number::Inexact(n) if n.is_nan())
                    || matches!(t, Number::Inexact(n) if n.is_nan())
                    || special_x && special_t
                {
                    f64::NAN
                } else if special_t {
                    0.0
                } else {
                    x.as_f64()
                },
            ));
            return Ok(work);
        }
        let (x, t) = crate::runtime_costs::integers(vm, &[x, t], || {
            Ok((crate::numeric::exact(x)?, crate::numeric::exact(t)?))
        })?;
        if t.is_zero() {
            work.special = Some(crate::numeric::inexact(x, approx));
            return Ok(work);
        }
        work.negative = x.is_negative();
        crate::runtime_costs::rationals(vm, &[&x, &t], || {
            let common = x.denom().gcd(t.denom());
            let scale = t.denom() / &common;
            let center = x.numer().abs() * &scale;
            let radius = t.numer().abs() * (x.denom() / common);
            if center > radius {
                let den = x.denom() * scale;
                // 上下界只用于整除和取余，保留公共分母可避免归约整个区间。
                work.lo = BigRational::new_raw(&center - &radius, den.clone());
                work.hi = BigRational::new_raw(center + radius, den);
                work.stage = RationalizeStage::Explore;
            }
            Ok(())
        })?;
        Ok(work)
    }

    fn advance(&mut self, vm: &Vm) -> Result<Option<Number>> {
        vm.charge_work(0)?;
        if let Some(value) = self.special.take() {
            self.stage = RationalizeStage::Complete;
            return Ok(Some(value));
        }
        match self.stage {
            RationalizeStage::Explore => {
                vm.charge_work(1)?;
                if self.prefix.len() > 16384 {
                    return Err(Error::try_message(
                        ErrorKind::Restriction,
                        "Rationalize continued fraction limit exceeded",
                    ));
                }
                let ((lower, left_rem), (upper, right_rem)) =
                    crate::runtime_costs::rationals(vm, &[&self.lo, &self.hi], || {
                        Ok((
                            self.lo.numer().div_rem(self.lo.denom()),
                            self.hi.numer().div_rem(self.hi.denom()),
                        ))
                    })?;
                if left_rem.is_zero() {
                    self.result = BigRational::from_integer(lower);
                    self.stage = RationalizeStage::Reconstruct;
                } else if lower != upper {
                    self.result = BigRational::from_integer(lower + 1);
                    self.stage = RationalizeStage::Reconstruct;
                } else {
                    crate::runtime_costs::reserve(vm, 1, 32)?;
                    self.prefix.try_reserve(1).map_err(|_| {
                        Error::allocation_failed("Rationalize workspace allocation failed")
                    })?;
                    self.prefix.push(lower);
                    let next_lo = BigRational::new_raw(self.hi.denom().clone(), right_rem);
                    self.hi = BigRational::new_raw(self.lo.denom().clone(), left_rem);
                    self.lo = next_lo;
                }
                Ok(None)
            }
            RationalizeStage::Reconstruct => {
                if let Some(p) = self.prefix.pop() {
                    let n = self.result.numer();
                    let d = self.result.denom();
                    self.result = crate::runtime_costs::bigints(vm, &[&p, n, d], || {
                        Ok(BigRational::new_raw(&p * n + d, n.clone()))
                    })?;
                    return Ok(None);
                }
                let result = core::mem::replace(&mut self.result, BigRational::zero());
                let result = if self.negative { -result } else { result };
                self.stage = RationalizeStage::Complete;
                Ok(Some(crate::numeric::inexact(result, self.approx)))
            }
            RationalizeStage::Complete => Err(Error::try_message(
                ErrorKind::State,
                "Rationalize work already completed",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{ErrorKind, RunState, Vm};

    const CASES: [(&str, &str); 3] = [
        (
            "(rationalize 121393/196418 1/1000000000000)",
            "121393/196418",
        ),
        ("(gcd 121393 196418)", "1"),
        ("(lcm 121393 196418)", "23843770274"),
    ];

    fn pending(source: &str) -> Vm {
        let mut vm = Vm::default();
        vm.start(source).unwrap();
        for _ in 0..1000 {
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
            if vm.native_work.is_some() {
                return vm;
            }
        }
        panic!("numeric work was not scheduled: {source}");
    }

    #[test]
    fn numeric_loops_yield_and_deliver_the_result_once() {
        for (source, expected) in CASES {
            let mut vm = pending(source);
            let mut polls = 0;
            loop {
                polls += 1;
                assert!(polls < 1000);
                if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                    assert_eq!(result.values, [expected], "{source}");
                    break;
                }
            }
            assert!(polls > 20, "{source}: {polls}");
        }
    }

    #[test]
    fn cancellation_retires_each_numeric_state_and_recovers() {
        for (source, _) in CASES {
            let mut vm = pending(source);
            vm.run_slice(2).unwrap();
            vm.cancellation.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
            assert!(vm.native_work.is_none());
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn collection_between_every_poll_preserves_numeric_state() {
        for (source, expected) in CASES {
            let mut vm = pending(source);
            loop {
                vm.try_collect_garbage().unwrap();
                if let RunState::Complete(result) = vm.run_slice(1).unwrap() {
                    assert_eq!(result.values, [expected], "{source}");
                    break;
                }
            }
        }
    }

    #[test]
    fn scheduled_and_direct_numeric_paths_preserve_edge_semantics() {
        for (source, expected) in [
            ("(rationalize -121393/196418 0)", "-121393/196418"),
            ("(rationalize 3/10 -1/10)", "1/3"),
            ("(rationalize 1/10 1)", "0"),
            ("(rationalize 1/10 +inf.0)", "0.0"),
            ("(rationalize +inf.0 1)", "+inf.0"),
            ("(gcd)", "0"),
            ("(lcm)", "1"),
            ("(gcd 0 -42 56)", "14"),
            ("(lcm 0 -42 56)", "0"),
            ("(gcd 42.0 -56)", "14.0"),
            ("(lcm -42 56.0)", "168.0"),
        ] {
            assert_eq!(
                Vm::default().eval(source).unwrap().values,
                [expected],
                "{source}"
            );
        }
        let mut vm = Vm::default();
        assert_eq!(vm.eval("(gcd 1 3/2)").unwrap_err().kind, ErrorKind::Type);
        assert_eq!(vm.eval("42").unwrap().values, ["42"]);
    }

    #[test]
    fn paused_loops_share_the_budget_and_cannot_hide_resource_failures() {
        use crate::{ResourceLimits, resources::ResourceBudget};
        for (source, _) in CASES {
            let mut vm = pending(source);
            vm.attach_budget(Some(
                ResourceBudget::new(ResourceLimits {
                    allocation_bytes: 1 << 20,
                    source_bytes: 0,
                    snapshot_bytes: 0,
                    work_units: 1,
                })
                .unwrap(),
            ));
            let error = loop {
                match vm.run_slice(1) {
                    Err(error) => break error,
                    Ok(RunState::Yielded) => (),
                    _ => panic!("numeric work bypassed the budget: {source}"),
                }
            };
            assert_eq!(error.kind, ErrorKind::Resource, "{source}");
            assert!(vm.resources().work_units <= 1);
            assert!(vm.native_work.is_none());
            assert_eq!(vm.eval("42").unwrap().values, ["42"]);
        }
    }

    #[test]
    fn direct_and_scheduled_work_use_the_same_state_machine() {
        use super::*;
        let vm = Vm::default();
        for lcm in [false, true] {
            let inputs = alloc::vec![Number::integer(121393), Number::integer(196418)];
            let expected = NativeWork::IntegerFold(IntegerFold::new(inputs.clone(), lcm))
                .finish(&vm)
                .unwrap();
            let mut work = NativeWork::IntegerFold(IntegerFold::new(inputs, lcm));
            let observed = loop {
                if let Some(value) = work.advance(&vm).unwrap() {
                    break value;
                }
            };
            assert!(observed.equivalent(&expected));
            assert_eq!(work.advance(&vm).unwrap_err().kind, ErrorKind::State);
        }
        let x = Number::Exact(BigRational::new(121393.into(), 196418.into()));
        let zero = Number::integer(0);
        let expected = NativeWork::Rationalize(Rationalize::new(&vm, &x, &zero).unwrap())
            .finish(&vm)
            .unwrap();
        let mut work = NativeWork::Rationalize(Rationalize::new(&vm, &x, &zero).unwrap());
        let observed = loop {
            if let Some(value) = work.advance(&vm).unwrap() {
                break value;
            }
        };
        assert!(observed.equivalent(&expected));
        assert_eq!(work.advance(&vm).unwrap_err().kind, ErrorKind::State);
    }

    #[test]
    fn suspended_numeric_tail_calls_keep_the_active_primitive_and_locals() {
        for (name, args) in [
            ("rationalize", "121393/196418 0"),
            ("gcd", "121393 196418"),
            ("lcm", "121393 196418"),
        ] {
            let source = alloc::format!(
                "(define (compute x) ({name} x {})) (compute {})",
                args.split_once(' ').unwrap().1,
                args.split_once(' ').unwrap().0
            );
            let mut vm = pending(&source);
            vm.try_collect_garbage().unwrap();
            let event = vm.debug_event();
            assert_eq!(event.procedure, name);
            assert_eq!(event.operation, alloc::format!("CALL {name}"));
            assert!(event.tail_call);
            assert!(
                vm.debug_snapshot(None)
                    .frames
                    .iter()
                    .any(|f| f.procedure == "compute")
            );
            vm.cancel();
            assert_eq!(vm.run_slice(1).unwrap_err().kind, ErrorKind::Cancelled);
        }
    }
}

#[cfg(test)]
#[path = "arithmetic_fold_tests.rs"]
mod arithmetic_fold_tests;

#[cfg(test)]
mod paged_root_tests {
    use super::*;
    use crate::gc_work::{RootScan, Worklist};
    use crate::{Cancellation, RunState};

    const SETUP: &str = "(define xs (vector->list (make-vector 1024 7)))
        (define chars (vector->list (make-vector 1024 #\\a)))
        (define text (make-string 1024 #\\a))
        (define texts (vector->list (make-vector 128 text)))
        (define a (make-vector 1024 (cons 1 2)))
        (define b (make-vector 1024 (cons 1 2)))";

    fn compare(work: &PendingWork) -> usize {
        let mut expected = Vec::new();
        work.reference_roots(&mut expected, &mut RootScan::new(None))
            .unwrap();
        let mut offset = 0;
        let mut actual = Vec::new();
        assert_eq!(
            work.roots_step(&mut offset, &mut actual, 0, None).unwrap(),
            expected.is_empty()
        );
        assert_eq!(offset, 0);
        assert!(actual.is_empty());
        let token = Cancellation::after_polls(1).0;
        assert_eq!(
            work.roots_step(&mut offset, &mut actual, 7, Some(&token))
                .unwrap_err()
                .kind,
            ErrorKind::Cancelled
        );
        assert_eq!(offset, 0);
        assert!(actual.is_empty());
        let mut steps = 0;
        loop {
            let previous = offset;
            let produced = actual.len();
            let complete = work.roots_step(&mut offset, &mut actual, 7, None).unwrap();
            assert!(offset - previous <= 7);
            assert!(actual.len() - produced <= 7);
            steps += 1;
            assert!(steps < 100_000);
            if complete {
                break;
            }
        }
        assert_eq!(actual, expected, "{} roots", work.name());
        let count = actual.len();
        assert!(work.roots_step(&mut offset, &mut actual, 64, None).unwrap());
        assert_eq!(actual.len(), count);
        steps
    }

    #[test]
    fn paged_native_roots_match_prior_collectors_across_wide_operations() {
        let cases = [
            ("append", "(append xs xs)"),
            ("apply", "(apply list xs)"),
            ("list->vector", "(list->vector xs)"),
            ("reverse", "(reverse xs)"),
            ("=", "(apply = xs)"),
            ("max", "(apply max xs)"),
            ("string=?", "(apply string=? texts)"),
            ("char=?", "(apply char=? chars)"),
            ("boolean=?", "(apply boolean=? (map (lambda (x) #t) xs))"),
            ("equal?", "(equal? a b)"),
            ("member", "(member a (list b))"),
            ("error", "(guard (e (else #f)) (apply error #f text xs))"),
            ("string", "(apply string chars)"),
            ("string-append", "(apply string-append texts)"),
        ];
        let mut wide = 0;
        for (name, program) in cases {
            let mut vm = Vm::default();
            vm.eval(SETUP).unwrap();
            vm.start(program).unwrap();
            let mut seen = 0;
            for _ in 0..200_000 {
                if let Some(work) = &vm.native_work {
                    if work.name() == name {
                        wide += usize::from(compare(work) > 1);
                        seen += 1;
                    }
                }
                match vm.run_slice(1).unwrap() {
                    RunState::Complete(_) => break,
                    RunState::Yielded => (),
                    #[cfg(feature = "std")]
                    RunState::Waiting { .. } => panic!("unexpected host wait"),
                }
            }
            assert!(seen > 0, "missing native phase: {name}");
            assert!(!vm.is_running(), "operation did not finish: {name}");
        }
        assert!(wide > cases.len());
    }

    #[test]
    fn failing_root_output_does_not_publish_a_resume_position() {
        struct Refused {
            written: usize,
            fail_at: usize,
        }
        impl crate::gc_work::TraceSink<crate::heap::Value> for Refused {
            fn push(&mut self, _: crate::heap::Value) {
                self.written += 1;
            }
            fn check(&self) -> Result<()> {
                if self.written >= self.fail_at {
                    Err(Error::allocation_failed("refused roots"))
                } else {
                    Ok(())
                }
            }
        }
        let mut vm = Vm::default();
        vm.eval(SETUP).unwrap();
        vm.start("(append xs xs)").unwrap();
        for _ in 0..10_000 {
            if let Some(work) = &vm.native_work {
                for fail_at in [0, 3] {
                    let mut offset = 0;
                    let mut refused = Refused {
                        written: 0,
                        fail_at,
                    };
                    assert_eq!(
                        work.roots_step(&mut offset, &mut refused, 64, None)
                            .unwrap_err()
                            .kind,
                        ErrorKind::Resource
                    );
                    assert_eq!(offset, 0);
                    assert!(refused.written <= 64);
                }
                let mut offset = 0;
                let mut recovered = Worklist::new();
                while !work
                    .roots_step(&mut offset, &mut recovered, 64, None)
                    .unwrap()
                {}
                assert!(recovered.check().is_ok());
                return;
            }
            assert!(matches!(vm.run_slice(1).unwrap(), RunState::Yielded));
        }
        panic!("native operation not reached");
    }
}
