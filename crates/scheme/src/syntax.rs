use crate::{
    Error, ErrorKind, Result,
    compiler::{Datum, DefinitionReference, Identifier, IdentifierBinding},
    heap::{Object, Value},
    primitives::Action,
    vm::{Vm, return_bundle},
};
#[cfg(test)]
use alloc::vec;
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    pub imports: Option<crate::libraries::SharedImports>,
    pub bindings: BTreeMap<String, IdentifierBinding>,
    pub local_slots: BTreeSet<String>,
    pub epoch: usize,
    pub input: bool,
    pub input_origin: Option<String>,
    pub records: BTreeMap<String, (String, String)>,
    pub definition_regions: Vec<usize>,
    pub definition_references: BTreeMap<String, DefinitionReference>,
}
impl Context {
    pub(crate) fn binding<'a>(
        &'a self,
        name: &'a str,
    ) -> crate::compiler::ResolvedBinding<&'a str> {
        if let Some(local) = self.bindings.get(name) {
            return local.map_name(String::as_str);
        }
        self.imports
            .as_ref()
            .and_then(|imports| imports.get(name))
            .map_or(
                crate::compiler::ResolvedBinding::Unbound(name),
                crate::libraries::Binding::resolved,
            )
    }
    fn map_entries(&self) -> usize {
        self.bindings
            .len()
            .saturating_add(self.local_slots.len())
            .saturating_add(self.records.len())
            .saturating_add(self.definition_references.len())
    }

    fn bytes(&self) -> usize {
        core::mem::size_of::<Self>()
            + self
                .bindings
                .iter()
                .map(|(name, binding)| {
                    name.len()
                        + match binding {
                            IdentifierBinding::Runtime(s)
                            | IdentifierBinding::Standard(s)
                            | IdentifierBinding::Syntax(s)
                            | IdentifierBinding::Unbound(s) => s.len() + 32,
                            IdentifierBinding::Macro(_) => 32,
                        }
                        + 96
                })
                .sum::<usize>()
            + self.local_slots.iter().map(|s| s.len() + 48).sum::<usize>()
            + self
                .records
                .iter()
                .map(|(name, (rtd, rcd))| name.len() + rtd.len() + rcd.len() + 96)
                .sum::<usize>()
            + self
                .definition_references
                .iter()
                .map(|(name, reference)| {
                    name.len()
                        + reference.key.len()
                        + reference.regions.len() * core::mem::size_of::<usize>()
                        + 96
                })
                .sum::<usize>()
            + self.definition_regions.len() * core::mem::size_of::<usize>()
            + self.input_origin.as_ref().map_or(0, String::len)
    }
    pub(crate) fn reserve_copy(
        &self,
        budget: Option<&crate::resources::ResourceBudget>,
    ) -> Result<()> {
        if let Some(budget) = budget {
            let entries = self.map_entries();
            budget.check_allocation((entries as u64).saturating_mul(48))?;
            budget.check_work(entries as u64)?;
            budget.reserve(self.bytes() as u64, 0, 0, entries as u64)?;
        }
        Ok(())
    }
    pub(crate) fn shared(
        self,
        budget: Option<&crate::resources::ResourceBudget>,
    ) -> Result<triomphe::Arc<Self>> {
        if let Some(budget) = budget {
            budget.work(self.map_entries() as u64)?;
            budget.allocate(self.bytes() as u64)?;
        }
        share(self)
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Wrapped {
    pub datum: triomphe::Arc<Datum>,
    pub context: triomphe::Arc<Context>,
}

#[cfg(test)]
mod immutable_syntax_storage_tests {
    use super::*;

    fn input() -> Wrapped {
        Wrapped {
            datum: Datum::Symbol("a".repeat(8192), None).into(),
            context: triomphe::Arc::new(Context::default()),
        }
    }

    #[test]
    fn reading_a_syntax_object_reuses_its_datum_tree() {
        let original = Object::Syntax(input().into());
        let duplicate = original.clone();
        let (Object::Syntax(a), Object::Syntax(b)) = (&original, &duplicate) else {
            unreachable!()
        };
        assert!(core::ptr::eq(a.datum.as_ref(), b.datum.as_ref()));
    }

    #[test]
    fn reading_a_compiled_pattern_reuses_its_plan() {
        let plan = Plan::Template(Template::Constant(Box::new(input())));
        let original = Object::SyntaxPlan(plan.into());
        let duplicate = original.clone();
        let (Object::SyntaxPlan(a), Object::SyntaxPlan(b)) = (&original, &duplicate) else {
            unreachable!()
        };
        assert!(core::ptr::eq(a.as_ref(), b.as_ref()));
    }
}

#[cfg(test)]
mod syntax_storage_accounting_tests {
    use super::*;
    use crate::Datum as Data;

    fn wrapped(value: Data) -> usize {
        Wrapped {
            datum: Datum::Literal(value, None).into(),
            context: triomphe::Arc::new(Context::default()),
        }
        .bytes()
    }

    fn pattern(value: Data) -> usize {
        Plan::Pattern {
            pattern: Pattern::Constant(value),
            variables: Vec::new(),
        }
        .bytes()
    }

    #[test]
    fn stored_literals_do_not_depend_on_printed_escapes_or_digit_counts() {
        for size in [wrapped as fn(Data) -> usize, pattern] {
            assert_eq!(
                size(Data::String("a".repeat(4096))),
                size(Data::String("\n".repeat(4096)))
            );
            assert_eq!(
                size(Data::Bytevector(vec![0; 4096])),
                size(Data::Bytevector(vec![255; 4096]))
            );
        }
    }

    #[test]
    fn nested_constants_include_reserved_vector_slots_and_dotted_tail_storage() {
        for size in [wrapped as fn(Data) -> usize, pattern] {
            let nested = |capacity: usize| {
                let mut items = Vec::with_capacity(capacity);
                items.push(Data::Boolean(true));
                Data::List(vec![], Some(Box::new(Data::Vector(items))))
            };
            let extra = size(nested(128)) - size(nested(1));
            assert_eq!(extra, 127 * core::mem::size_of::<Data>());
        }
    }

    #[test]
    fn wrapped_identifier_keeps_binding_and_definition_storage() {
        let identifier = |width: usize| Wrapped {
            datum: (Datum::Identifier(Box::new(Identifier {
                source: None,
                name: "x".into(),
                key: "x".into(),
                reference: None,
                binding: IdentifierBinding::Runtime("b".repeat(width)),
                definition: Some(DefinitionReference {
                    key: "k".repeat(width),
                    regions: vec![0; width],
                }),
            })))
            .into(),
            context: triomphe::Arc::new(Context::default()),
        };
        assert_eq!(
            identifier(101).bytes() - identifier(1).bytes(),
            100 * (2 + core::mem::size_of::<usize>())
        );
    }
}

impl Wrapped {
    pub fn bytes(&self) -> usize {
        fn size(d: &Datum) -> usize {
            core::mem::size_of::<Datum>()
                + match d {
                    Datum::Identifier(id) => {
                        let binding = match &id.binding {
                            IdentifierBinding::Runtime(name)
                            | IdentifierBinding::Standard(name)
                            | IdentifierBinding::Syntax(name)
                            | IdentifierBinding::Unbound(name) => name.capacity(),
                            IdentifierBinding::Macro(_) => 0,
                        };
                        let definition = id.definition.as_ref().map_or(0, |reference| {
                            reference.key.capacity()
                                + reference.regions.capacity() * core::mem::size_of::<usize>()
                        });
                        id.name.capacity()
                            + id.key.capacity()
                            + core::mem::size_of::<Identifier>()
                            + binding
                            + definition
                    }
                    Datum::Symbol(s, _) => s.len(),
                    Datum::List(items, tail, _) => {
                        items.iter().map(size).sum::<usize>() + tail.as_deref().map_or(0, size)
                    }
                    Datum::Vector(items, _) => items.iter().map(size).sum(),
                    Datum::Literal(d, _) | Datum::Constant(d) => d.payload_bytes(),
                    _ => 0,
                }
        }
        // The immutable backing context is reserved once by Context::shared.
        size(self.datum.as_ref()) + core::mem::size_of::<Self>() + core::mem::size_of::<usize>()
    }
}
pub(crate) const NAMES: &[&str] = &[
    "identifier?",
    "bound-identifier=?",
    "free-identifier=?",
    "syntax->datum",
    "datum->syntax",
    "generate-temporaries",
    "make-variable-transformer",
    "syntax-violation",
];
mod matching;
pub(crate) use matching::{Pattern, Plan, Template};
pub(crate) const INTERNAL: &[&str] = &["%syntax-match", "%syntax-render", "%syntax-splice"];

#[cfg(test)]
mod conversion_storage_tests {
    use super::*;

    fn conversion_budget(vm: &mut Vm, bytes: u64) {
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
    }

    #[test]
    fn wrapping_a_string_reserves_its_exact_utf8_payload() {
        let mut vm = Vm::default();
        let text = "aλ水🦀";
        let input = vm
            .heap
            .alloc(Object::String(text.chars().collect(), false))
            .unwrap();
        let template = Wrapped {
            datum: Datum::Unspecified.into(),
            context: triomphe::Arc::new(Context::default()),
        };
        let encode = |vm: &mut Vm| wrap(vm, &input, &template, 0, &mut ActiveObjects::default());
        conversion_budget(&mut vm, text.len() as u64 - 1);
        assert_eq!(encode(&mut vm).unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.resources().allocation_bytes, 0);
        conversion_budget(&mut vm, text.len() as u64);
        let Datum::Literal(crate::Datum::String(copy), _) = encode(&mut vm).unwrap() else {
            panic!("expected a string")
        };
        assert_eq!(copy, text);
        assert_eq!(vm.resources().allocation_bytes, text.len() as u64);
    }

    #[test]
    fn identifier_copy_budget_covers_existing_and_renamed_bindings() {
        let mut vm = Vm::default();
        let template = Wrapped {
            datum: (Datum::Identifier(Box::new(Identifier {
                name: "base".into(),
                key: "key".into(),
                binding: IdentifierBinding::Runtime("r".repeat(4096)),
                source: None,
                definition: Some(DefinitionReference {
                    key: "old".into(),
                    regions: vec![1; 1024],
                }),
                reference: None,
            })))
            .into(),
            context: triomphe::Arc::new(Context {
                bindings: [("other".into(), IdentifierBinding::Runtime("s".repeat(4096)))]
                    .into_iter()
                    .collect(),
                definition_references: [(
                    "other".into(),
                    DefinitionReference {
                        key: "from-definition".into(),
                        regions: vec![3; 1024],
                    },
                )]
                .into_iter()
                .collect(),
                definition_regions: vec![5; 1024],
                ..Default::default()
            }),
        };
        for name in ["base", "other", "new"] {
            let input = Value::Symbol(name.into());
            let convert =
                |vm: &mut Vm| wrap(vm, &input, &template, 0, &mut ActiveObjects::default());
            conversion_budget(&mut vm, 512);
            assert!(matches!(convert(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
            conversion_budget(&mut vm, 32768);
            let Datum::Identifier(id) = convert(&mut vm).unwrap() else {
                panic!("expected identifier")
            };
            assert_eq!(id.name, name);
            assert_eq!(
                id.key,
                if name == "base" {
                    "key".into()
                } else {
                    format!("key/{name}")
                }
            );
            let (binding, def_key, region) = match name {
                "base" => (IdentifierBinding::Runtime("r".repeat(4096)), "old", 1),
                "other" => (
                    IdentifierBinding::Runtime("s".repeat(4096)),
                    "from-definition",
                    3,
                ),
                _ => (IdentifierBinding::Unbound(name.into()), name, 5),
            };
            assert_eq!(id.binding, binding);
            let definition = id.definition.unwrap();
            assert_eq!(definition.key, def_key);
            assert_eq!(definition.regions, vec![region; 1024]);
        }
    }

    #[test]
    fn symbol_export_budget_covers_the_owned_utf8_spelling() {
        let mut vm = Vm::default();
        let name = "λ".repeat(4096);
        let datum = Datum::Symbol(name.clone(), None);
        conversion_budget(&mut vm, 128);
        assert!(
            matches!(strip_datum(&mut vm, &datum, 0, &mut ActiveObjects::default()), Err(e) if e.kind == ErrorKind::Resource)
        );
        conversion_budget(&mut vm, 16384);
        assert_eq!(
            strip_datum(&mut vm, &datum, 0, &mut ActiveObjects::default()).unwrap(),
            Value::Symbol(name.as_str().into())
        );
    }

    fn check_stripped_children(vector: bool, dotted: bool) {
        let mut vm = Vm::default();
        let width = 64usize;
        let children = (0..width)
            .map(|_| Datum::Literal(crate::Datum::String("abc".into()), None))
            .collect();
        let datum = if vector {
            Datum::Vector(children, None)
        } else {
            Datum::List(
                children,
                dotted.then(|| Box::new(Datum::Boolean(false, None))),
                None,
            )
        };
        let input = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(Wrapped {
                datum: datum.into(),
                context: triomphe::Arc::new(Context::default()),
            })))
            .unwrap();
        let live = vm.heap.live;
        let convert = |vm: &mut Vm| call(vm, "syntax->datum", vec![input.clone()]);
        conversion_budget(&mut vm, (width * core::mem::size_of::<Value>()) as u64 - 1);
        assert!(matches!(convert(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
        assert_eq!(vm.resources().allocation_bytes, 0);
        conversion_budget(&mut vm, 131072);
        let Action::Return(values) = convert(&mut vm).unwrap() else {
            unreachable!()
        };
        let exported = vm.export(&values[0]).unwrap();
        let expected = vec![crate::Datum::String("abc".into()); width];
        assert_eq!(
            exported,
            if vector {
                crate::Datum::Vector(expected)
            } else {
                crate::Datum::List(
                    expected,
                    dotted.then(|| Box::new(crate::Datum::Boolean(false))),
                )
            }
        );
    }

    #[test]
    fn syntax_list_reserves_children_before_converting_the_first_element() {
        check_stripped_children(false, false);
        check_stripped_children(false, true);
    }

    #[test]
    fn syntax_vector_reserves_children_before_converting_the_first_element() {
        check_stripped_children(true, false);
    }

    #[test]
    fn stripping_a_vector_rejects_its_workspace_before_building_elements() {
        let mut vm = Vm::default();
        let items = vec![Value::Character('x'); 8];
        let input = vm
            .heap
            .alloc(Object::Vector(items.clone().into(), false))
            .unwrap();
        let live = vm.heap.live;
        conversion_budget(
            &mut vm,
            (items.len() * core::mem::size_of::<Value>()) as u64 - 1,
        );
        let convert = |vm: &mut Vm| strip(vm, &input, 0, &mut ActiveObjects::default());
        assert_eq!(convert(&mut vm).unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(vm.heap.live, live);
        assert_eq!(vm.resources().allocation_bytes, 0);
        conversion_budget(&mut vm, 8192);
        let output = convert(&mut vm).unwrap();
        assert_ne!(output, input);
        for v in [&input, &output] {
            let Object::Vector(values, _) = vm.heap.get(v).unwrap() else {
                panic!("expected a vector")
            };
            assert_eq!(values, &items);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    fn returned(action: Action) -> Value {
        let Action::Return(mut values) = action else {
            panic!("Expected synchronous result")
        };
        assert_eq!(values.len(), 1);
        values.remove(0)
    }
    #[test]
    fn datum_to_syntax_preserves_embedded_syntax_object_identity() {
        let mut vm = Vm::default();
        let make_id = |name: &str, slot: &str| Wrapped {
            datum: (Datum::Identifier(Box::new(Identifier {
                name: name.into(),
                key: slot.into(),
                binding: IdentifierBinding::Runtime(slot.into()),
                reference: None,
                definition: None,
                source: None,
            })))
            .into(),
            context: triomphe::Arc::new(Context {
                local_slots: [slot.into()].into_iter().collect(),
                epoch: 1,
                ..Default::default()
            }),
        };
        let embedded = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(make_id("x", "inner/x"))))
            .unwrap();
        let _embedded_root = vm.roots.keep(embedded.clone()).unwrap();
        let template = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(make_id("k", "outer/k"))))
            .unwrap();
        let input = vm
            .list(core::slice::from_ref(&embedded), Value::Nil, true)
            .unwrap();
        let mixed = returned(call(&mut vm, "datum->syntax", vec![template, input]).unwrap());
        let items = list_elements(&mut vm, &mixed).unwrap();
        assert_eq!(items, [embedded]);
        let stripped = returned(call(&mut vm, "syntax->datum", vec![mixed]).unwrap());
        assert_eq!(vm.export(&stripped).unwrap().write(), "(x)");
    }
    #[test]
    fn generated_temporary_identities_and_context_roundtrips_remain_hygienic() {
        let mut vm = Vm::default();
        for count in [1, 2, 8, 32] {
            let input = vec!["x"; count].join(" ");
            let source = format!(
                "(import (rnrs)) (let ((ts (generate-temporaries '({input})))) \
                 (for-all (lambda (t) \
                   (let ((copy (datum->syntax t (syntax->datum t))) \
                         (user (datum->syntax #'anchor (syntax->datum t)))) \
                     (and (identifier? t) (bound-identifier=? t t) (free-identifier=? t t) \
                          (bound-identifier=? t copy) (free-identifier=? t copy) \
                          (not (bound-identifier=? t user)) \
                          (not (free-identifier=? t user))))) ts))"
            );
            assert_eq!(vm.eval(&source).unwrap().values, ["#t"]);
        }
        let source = "(import (rnrs)) \
            (define temporary-2 42) \
            (define-syntax twice (lambda (s) (syntax-case s () ((_ e) \
              (with-syntax (((t) (generate-temporaries #'(e)))) \
                #'(let ((t e)) (+ t t temporary-2))))))) \
            (let ((n 0)) (list (twice (begin (set! n (+ n 1)) n)) n))";
        assert_eq!(vm.eval(source).unwrap().values, ["(44 1)"]);
        assert_eq!(vm.eval("(import (rnrs)) (+ 20 22)").unwrap().values, ["42"]);
    }
    #[test]
    fn default_environment_keeps_all_public_syntax_procedures_after_bootstrap() {
        let mut vm = Vm::default();
        let names = NAMES.join(" ");
        assert_eq!(
            vm.eval(&format!("(map procedure? (list {names}))"))
                .unwrap()
                .values,
            ["(#t #t #t #t #t #t #t #t)"]
        );
        assert_eq!(
            vm.eval(
                "(let ((t (car (generate-temporaries '(x))))) \
                (list (identifier? t) (bound-identifier=? t #'temporary-1) \
                  (free-identifier=? t #'temporary-1)))"
            )
            .unwrap()
            .values,
            ["(#t #f #f)"]
        );
        assert_eq!(
            vm.eval(
                "(let ((id identifier?)) \
                (let-syntax ((check (lambda (s) \
                  (if (free-identifier=? #'identifier? (datum->syntax #'anchor 'identifier?)) \
                    #'(id #'x) #'#f)))) (check)))"
            )
            .unwrap()
            .values,
            ["#t"]
        );
        assert!(
            vm.eval("(syntax-violation 'macro \"bad syntax\" '(macro))")
                .is_err()
        );
        assert_eq!(vm.eval("(+ 20 22)").unwrap().values, ["42"]);
    }
}
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
#[cfg(test)]
mod syntax_list_workspace_tests {
    use super::*;

    fn limit(vm: &mut Vm, bytes: u64) {
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
                ..Default::default()
            })
            .unwrap(),
        ));
    }

    #[test]
    fn temporary_generation_depends_only_on_list_length() {
        let mut vm = Vm::default();
        let object = Wrapped {
            datum: Datum::List(vec![Datum::Symbol("x".repeat(65536), None)], None, None).into(),
            context: triomphe::Arc::new(Context::default()),
        };
        let list = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(object)))
            .unwrap();
        limit(&mut vm, 4096);
        let Action::Return(value) = call(&mut vm, "generate-temporaries", vec![list]).unwrap()
        else {
            panic!("expected a list")
        };
        let pair = vm.heap.get(&value[0]).unwrap();
        assert!(matches!(pair, Object::Pair(car, Value::Nil, _) if identifier(&vm, car).is_ok()));
    }

    #[test]
    fn spine_workspace_is_charged_before_collecting_pairs() {
        let mut vm = Vm::default();
        let list = vm
            .heap
            .alloc(Object::Pair(Value::Boolean(true), Value::Nil, true))
            .unwrap();
        limit(&mut vm, 1);
        assert!(matches!(list_elements(&mut vm,&list), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.resources().allocation_bytes, 0);
    }

    #[test]
    fn generated_names_and_bindings_cover_decimal_width_changes() {
        let mut vm = Vm::default();
        let context = Context::default().shared(None).unwrap();
        let owner = vm.roots.identity();
        for serial in [1, 9, 10, 99, 100, u64::MAX - 1, u64::MAX] {
            let value = temporary_identifier(&mut vm, &context, serial).unwrap();
            let syntax = identifier(&vm, &value).unwrap();
            let Datum::Identifier(id) = syntax.datum.as_ref() else {
                panic!("expected identifier")
            };
            assert_eq!(id.name, format!("temporary-{serial}"));
            assert_eq!(id.key, format!("\0temporary/{owner}/{serial}"));
            assert!(matches!(&id.binding, IdentifierBinding::Unbound(key) if *key == id.key));
            assert!(triomphe::Arc::ptr_eq(&syntax.context, &context));
        }
    }

    #[test]
    fn failing_temporary_batch_preserves_identity_counter() {
        let mut vm = Vm::default();
        let list = vm
            .list(&[Value::Nil, Value::Nil], Value::Nil, true)
            .unwrap();
        vm.syntax_temporary = u64::MAX - 1;
        assert!(
            matches!(call(&mut vm, "generate-temporaries", vec![list]), Err(e) if e.kind == ErrorKind::Resource)
        );
        assert_eq!(vm.syntax_temporary, u64::MAX - 1);
    }
}
#[cfg(test)]
mod identifier_comparison_tests {
    use super::*;

    fn input(vm: &mut Vm, width: usize, regions: usize) -> Value {
        let name = "x".repeat(width);
        let datum = Datum::Identifier(Box::new(Identifier {
            key: name.clone(),
            binding: IdentifierBinding::Unbound(name.clone()),
            name,
            source: None,
            reference: None,
            definition: Some(DefinitionReference {
                key: "x".into(),
                regions: vec![usize::MAX; regions],
            }),
        }));
        vm.heap
            .alloc(Object::Syntax(triomphe::Arc::new(Wrapped {
                datum: datum.into(),
                context: triomphe::Arc::new(Context::default()),
            })))
            .unwrap()
    }

    fn limit(vm: &mut Vm, work: u64, bytes: u64) {
        vm.attach_budget(Some(
            crate::resources::ResourceBudget::new(crate::ResourceLimits {
                work_units: work,
                allocation_bytes: bytes,
                source_bytes: 0,
                snapshot_bytes: 0,
            })
            .unwrap(),
        ));
    }

    #[test]
    fn runtime_comparisons_leave_no_expansion_records() {
        let mut vm = Vm::default();
        let id = input(&mut vm, 256, 1);
        for _ in 0..64 {
            assert!(
                matches!(call(&mut vm, "free-identifier=?", vec![id.clone(), id.clone()]),
                             Ok(Action::Return(values)) if values == [Value::Boolean(true)])
            );
        }
        assert!(vm.expansion_binding_uses.is_none());
    }

    #[test]
    fn bound_comparison_meters_long_names() {
        let mut vm = Vm::default();
        let id = input(&mut vm, 8192, 0);
        limit(&mut vm, 10, 1024);
        assert!(
            matches!(call(&mut vm, "bound-identifier=?", vec![id.clone(), id]),
                         Err(e) if e.kind == ErrorKind::Resource)
        );
    }

    #[test]
    fn free_comparison_meters_visits_to_missing_definition_regions() {
        let mut vm = Vm::default();
        let id = input(&mut vm, 1, 256);
        limit(&mut vm, 10, 1024);
        assert!(
            matches!(call(&mut vm, "free-identifier=?", vec![id.clone(), id]),
                         Err(e) if e.kind == ErrorKind::Resource)
        );
    }

    #[test]
    fn inferred_syntax_who_charges_the_identifier_before_building_a_condition() {
        let mut vm = Vm::default();
        let id = input(&mut vm, 8192, 0);
        let msg = vm.heap.alloc(Object::String(vec!['x'], false)).unwrap();
        let raise = |vm: &mut Vm| {
            call(
                vm,
                "syntax-violation",
                vec![Value::Boolean(false), msg.clone(), id.clone()],
            )
        };
        let live = vm.heap.live;
        limit(&mut vm, 512, 1 << 20);
        assert!(matches!(raise(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert_eq!(vm.heap.live, live);
        limit(&mut vm, 100000, 1 << 20);
        assert!(matches!(
            raise(&mut vm),
            Ok(Action::RaiseCoded(_, ErrorKind::Syntax))
        ));
    }

    #[test]
    fn inferred_syntax_who_skips_the_payload_of_a_nonidentifier_head() {
        let mut vm = Vm::default();
        let wrapped = Wrapped {
            datum: (Datum::List(
                vec![Datum::Literal(
                    crate::Datum::Bytevector(vec![42; 65536]),
                    None,
                )],
                None,
                None,
            ))
            .into(),
            context: triomphe::Arc::new(Context::default()),
        };
        let form = vm
            .heap
            .alloc(Object::Syntax(triomphe::Arc::new(wrapped)))
            .unwrap();
        let msg = vm.heap.alloc(Object::String(vec!['x'], false)).unwrap();
        limit(&mut vm, 4096, 8192);
        assert!(matches!(
            call(
                &mut vm,
                "syntax-violation",
                vec![Value::Boolean(false), msg, form]
            ),
            Ok(Action::RaiseCoded(_, ErrorKind::Syntax))
        ));
    }

    #[test]
    fn expansion_records_reserve_both_slots_before_retaining_identifiers() {
        let mut vm = Vm::default();
        let id = input(&mut vm, 8192, 0);
        let original = identifier(&vm, &id).unwrap();
        let slot = core::mem::size_of::<triomphe::Arc<Wrapped>>() as u64;
        vm.expansion_binding_uses = Some(Vec::new());
        let compare = |vm: &mut Vm| call(vm, "free-identifier=?", vec![id.clone(), id.clone()]);
        limit(&mut vm, 10000, 2 * slot - 1);
        assert!(matches!(compare(&mut vm), Err(e) if e.kind == ErrorKind::Resource));
        assert!(vm.expansion_binding_uses.as_ref().unwrap().is_empty());
        assert_eq!(vm.resources().allocation_bytes, 0);
        limit(&mut vm, 10000, 2 * slot);
        assert!(
            matches!(compare(&mut vm), Ok(Action::Return(values)) if values == [Value::Boolean(true)])
        );
        let uses = vm.expansion_binding_uses.take().unwrap();
        assert_eq!(uses.len(), 2);
        assert!(
            uses.iter()
                .all(|entry| triomphe::Arc::ptr_eq(entry, &original))
        );
        assert_eq!(vm.resources().allocation_bytes, 2 * slot);
    }
}
fn identifier(vm: &Vm, value: &Value) -> Result<triomphe::Arc<Wrapped>> {
    match vm.heap.get_optional(value) {
        Some(Object::Syntax(s)) if matches!(s.datum.as_ref(), Datum::Identifier(_)) => {
            Ok(s.clone())
        }
        _ => Err(assertion("Expected syntax identifier")),
    }
}
fn lookup_work(entries: usize, key: &str) -> u64 {
    let levels = usize::BITS - entries.leading_zeros();
    1 + u64::from(levels) * (1 + (key.len() as u64).div_ceil(32))
}

fn free_identifiers_equal(vm: &Vm, left: &Wrapped, right: &Wrapped) -> Result<bool> {
    let (Datum::Identifier(x), Datum::Identifier(y)) = (left.datum.as_ref(), right.datum.as_ref())
    else {
        return Ok(false);
    };
    fn resolve<'a>(vm: &'a Vm, id: &'a Identifier) -> Result<&'a IdentifierBinding> {
        for (key, region) in vm.realm.identifier_regions(id) {
            vm.charge_work(lookup_work(region.map_or(0, |map| map.len()), key))?;
            if let Some(found) = region.and_then(|map| map.get(key)) {
                return Ok(found);
            }
        }
        Ok(&id.binding)
    }
    let xb = resolve(vm, x)?;
    let yb = resolve(vm, y)?;
    vm.charge_work(1 + (xb.text_len().min(yb.text_len()) as u64).div_ceil(32))?;
    if xb != yb {
        return Ok(false);
    }
    if left.context.epoch == right.context.epoch {
        return Ok(true);
    }
    if let IdentifierBinding::Runtime(slot) = xb {
        for context in [&left.context, &right.context] {
            vm.charge_work(lookup_work(context.local_slots.len(), slot))?;
            if context.local_slots.contains(slot) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn record_binding_uses(vm: &mut Vm, operands: [&triomphe::Arc<Wrapped>; 2]) -> Result<()> {
    let Some(uses) = &vm.expansion_binding_uses else {
        return Ok(());
    };
    let tracked = operands.into_iter().filter(|operand| {
        matches!(operand.datum.as_ref(), Datum::Identifier(id) if matches!(id.binding,
            IdentifierBinding::Standard(_) | IdentifierBinding::Syntax(_) | IdentifierBinding::Unbound(_)))
    });
    let count = tracked.clone().count();
    let extra = if count > uses.capacity() - uses.len() {
        uses.len().max(count)
    } else {
        0
    };
    if extra > 0 {
        let bytes = extra.saturating_mul(core::mem::size_of::<triomphe::Arc<Wrapped>>());
        crate::runtime_costs::reserve(vm, extra as u64, bytes as u64)?;
    }
    let uses = vm.expansion_binding_uses.as_mut().unwrap();
    if extra > 0 {
        uses.try_reserve_exact(extra)
            .map_err(|_| Error::allocation_failed("Expansion binding storage exhausted"))?;
    }
    uses.extend(tracked.cloned());
    Ok(())
}
// 语法对象可以共享子图。只在当前遍历路径中判环，退出子树时移除对象。
#[derive(Default)]
pub(crate) struct ActiveObjects(hashbrown::HashTable<usize>);

fn hash_object_id(id: &usize) -> u64 {
    (*id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

impl ActiveObjects {
    fn enter(&mut self, vm: &Vm, id: usize, cycle: &'static str) -> Result<()> {
        self.enter_checked(id, ErrorKind::Assertion, cycle, || {
            crate::runtime_costs::reserve(vm, 1, (core::mem::size_of::<usize>() + 32) as u64)
        })
    }

    pub(crate) fn enter_checked(
        &mut self,
        id: usize,
        kind: ErrorKind,
        cycle: &'static str,
        charge: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let hash = hash_object_id(&id);
        if self.0.find(hash, |entry| *entry == id).is_some() {
            return Err(Error::try_message(kind, cycle));
        }
        charge()?;
        self.0
            .try_reserve(1, hash_object_id)
            .map_err(|_| Error::allocation_failed("Syntax cycle table allocation failed"))?;
        self.0.insert_unique(hash, id, hash_object_id);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn remove(&mut self, id: &usize) {
        if let Ok(entry) = self.0.find_entry(hash_object_id(id), |entry| entry == id) {
            entry.remove();
        }
    }
}

fn enter(vm: &Vm, active: &mut ActiveObjects, v: &Value) -> Result<usize> {
    let Value::Object(id) = v else {
        return Err(assertion("Expected aggregate syntax"));
    };
    active.enter(vm, *id, "Cyclic syntax object")?;
    Ok(*id)
}
fn vector_workspace<T>(
    vm: &Vm,
    active: &mut ActiveObjects,
    v: &Value,
    count: usize,
) -> Result<(usize, Vec<T>)> {
    if let Some(budget) = &vm.heap.budget {
        let bytes = count
            .saturating_mul(core::mem::size_of::<T>())
            .saturating_add(core::mem::size_of::<usize>() + 32);
        budget.check_allocation(bytes as u64)?;
    }
    Ok((enter(vm, active, v)?, matching::workspace(vm, count)?))
}
fn tick(vm: &mut Vm, depth: usize) -> Result<()> {
    if depth > vm.limits.syntax_depth {
        return Err(Error::try_message(
            ErrorKind::Restriction,
            "Syntax object exceeds structural limit",
        ));
    }
    vm.charge(1)
}
// Reserve the owner before converting any children. On a rejected publication
// all still-open frames move together to the VM without a further allocation.
#[derive(Default)]
struct StripFrames(Vec<Vec<Value>>);
impl StripFrames {
    fn open(&mut self, items: Vec<Value>) -> Result<()> {
        self.0
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Syntax conversion stack allocation failed"))?;
        self.0.push(items);
        Ok(())
    }
    fn top(&mut self) -> &mut Vec<Value> {
        self.0.last_mut().expect("open syntax conversion frame")
    }
    fn vector(&mut self, vm: &mut Vm) -> Result<Value> {
        let result = vm.heap.alloc_vector(self.top(), true)?;
        self.0.pop();
        Ok(result)
    }
    fn list(&mut self, vm: &mut Vm, mut tail: Value) -> Result<Value> {
        while let Some(value) = self.top().pop() {
            vm.charge_work(1)?;
            tail = vm.heap.alloc(Object::Pair(value, tail, true))?;
        }
        self.0.pop();
        Ok(tail)
    }
    fn convert(vm: &mut Vm, f: impl FnOnce(&mut Vm, &mut Self) -> Result<Value>) -> Result<Value> {
        let mut frames = Self::default();
        let result = f(vm, &mut frames);
        if !frames.0.is_empty() {
            vm.retire_construction(crate::vm::construction::ConstructionStorage::SyntaxFrames(
                frames.0,
            ));
        }
        result
    }
}

fn strip(vm: &mut Vm, v: &Value, depth: usize, active: &mut ActiveObjects) -> Result<Value> {
    StripFrames::convert(vm, |vm, frames| strip_inner(vm, v, depth, active, frames))
}
#[cfg(test)]
fn strip_datum(vm: &mut Vm, d: &Datum, depth: usize, active: &mut ActiveObjects) -> Result<Value> {
    StripFrames::convert(vm, |vm, frames| {
        strip_datum_inner(vm, d, depth, active, frames)
    })
}
fn strip_inner(
    vm: &mut Vm,
    v: &Value,
    depth: usize,
    active: &mut ActiveObjects,
    frames: &mut StripFrames,
) -> Result<Value> {
    tick(vm, depth)?;
    match vm.heap.get_optional(v) {
        Some(Object::Syntax(s)) => {
            let syntax = s.clone();
            strip_datum_inner(vm, syntax.datum.as_ref(), depth, active, frames)
        }
        Some(Object::Pair(..) | Object::PagedPair) => {
            let mut spine = Vec::new();
            frames.open(Vec::new())?;
            let mut tail = v.clone();
            while let Some((car, cdr, _)) = vm.heap.pair_fields(&tail) {
                let car = car.clone();
                tick(vm, depth)?;
                matching::reserve_next_slot(vm, &mut spine)?;
                matching::reserve_next_slot(vm, frames.top())?;
                spine.push(enter(vm, active, &tail)?);
                let item = strip_inner(vm, &car, depth + 1, active, frames)?;
                frames.top().push(item);
                tail = cdr;
            }
            let tail = strip_inner(vm, &tail, depth + 1, active, frames)?;
            for id in spine {
                active.remove(&id);
            }
            frames.list(vm, tail)
        }
        Some(Object::Vector(input, _)) => {
            let count = input.len();
            let (id, items) = vector_workspace(vm, active, v, count)?;
            frames.open(items)?;
            for index in 0..count {
                let Object::Vector(input, _) = vm.heap.get(v)? else {
                    unreachable!()
                };
                let element = input[index].clone();
                let item = strip_inner(vm, &element, depth + 1, active, frames)?;
                frames.top().push(item);
            }
            active.remove(&id);
            frames.vector(vm)
        }
        _ => Ok(v.clone()),
    }
}
fn strip_datum_inner(
    vm: &mut Vm,
    d: &Datum,
    depth: usize,
    active: &mut ActiveObjects,
    frames: &mut StripFrames,
) -> Result<Value> {
    tick(vm, depth)?;
    match d {
        Datum::Embedded(v) => strip_inner(vm, v, depth + 1, active, frames),
        Datum::Identifier(id) => vm.import_symbol(&id.name),
        Datum::Symbol(name, _) => vm.import_symbol(name),
        Datum::List(children, _, _) | Datum::Vector(children, _) => {
            frames.open(matching::workspace(vm, children.len())?)?;
            for child in children {
                let item = strip_datum_inner(vm, child, depth + 1, active, frames)?;
                frames.top().push(item);
            }
            if let Datum::List(_, tail, _) = d {
                let tail = tail
                    .as_deref()
                    .map(|d| strip_datum_inner(vm, d, depth + 1, active, frames))
                    .transpose()?
                    .unwrap_or(Value::Nil);
                frames.list(vm, tail)
            } else {
                frames.vector(vm)
            }
        }
        Datum::Literal(value, _) | Datum::Constant(value) => vm.import(value, false, depth),
        _ => vm.import(&d.runtime()?, false, depth),
    }
}
pub(crate) fn syntax_box<T>(value: T) -> Result<Box<T>> {
    <Box<T> as fallible_collections::FallibleBox<T>>::try_new(value)
        .map_err(|_| Error::allocation_failed("Syntax node allocation failed"))
}

pub(crate) fn identifier_text(value: &str) -> Result<String> {
    let mut copy = identifier_buffer(value.len())?;
    copy.push_str(value);
    Ok(copy)
}

pub(crate) fn copy_binding(
    binding: crate::compiler::ResolvedBinding<&str>,
) -> Result<IdentifierBinding> {
    use crate::compiler::ResolvedBinding::*;
    Ok(match binding {
        Runtime(s) => Runtime(identifier_text(s)?),
        Standard(s) => Standard(identifier_text(s)?),
        Syntax(s) => Syntax(identifier_text(s)?),
        Unbound(s) => Unbound(identifier_text(s)?),
        Macro(id) => Macro(id),
    })
}

pub(crate) fn copy_definition((key, regions): (&str, &[usize])) -> Result<DefinitionReference> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(regions.len())
        .map_err(|_| Error::allocation_failed("Syntax definition regions allocation failed"))?;
    copy.extend_from_slice(regions);
    Ok(DefinitionReference {
        key: identifier_text(key)?,
        regions: copy,
    })
}

pub(crate) fn copy_output_identifier(id: &Identifier, key: &str) -> Result<Box<Identifier>> {
    syntax_box(Identifier {
        source: id.source.clone(),
        name: identifier_text(&id.name)?,
        key: identifier_text(key)?,
        binding: copy_binding(id.binding.map_name(String::as_str))?,
        reference: id.reference.clone(),
        definition: id
            .definition
            .as_ref()
            .map(|reference| copy_definition((&reference.key, &reference.regions)))
            .transpose()?,
    })
}

fn wrap_identifier(
    vm: &Vm,
    template: &Wrapped,
    original: &Identifier,
    name: &str,
) -> Result<Datum> {
    let (key, binding, definition) = if name == original.name {
        let bytes = template.bytes() as u64;
        crate::runtime_costs::reserve(vm, bytes, bytes)?;
        (
            identifier_text(&original.key)?,
            original.binding.map_name(String::as_str),
            original
                .definition
                .as_ref()
                .map(|r| (r.key.as_str(), r.regions.as_slice())),
        )
    } else {
        let qualified = original.key != original.name;
        let prefix = if qualified {
            original.key.len().saturating_add(1)
        } else {
            0
        };
        let key_len = prefix.saturating_add(name.len());
        let binding = template.context.binding(name);
        let (def_key, regions) = template.context.definition_references.get(name).map_or(
            (name, template.context.definition_regions.as_slice()),
            |r| (r.key.as_str(), r.regions.as_slice()),
        );
        let bytes = core::mem::size_of::<Identifier>()
            .saturating_add(name.len())
            .saturating_add(key_len)
            .saturating_add(binding.text_len())
            .saturating_add(def_key.len())
            .saturating_add(core::mem::size_of_val(regions));
        crate::runtime_costs::reserve(vm, bytes as u64, bytes as u64)?;
        let mut key = String::new();
        key.try_reserve_exact(key_len)
            .map_err(|_| Error::allocation_failed("Syntax identifier key allocation failed"))?;
        if qualified {
            key.push_str(&original.key);
            key.push('/');
        }
        key.push_str(name);
        (key, binding, Some((def_key, regions)))
    };
    Ok(Datum::Identifier(syntax_box(Identifier {
        name: identifier_text(name)?,
        key,
        binding: copy_binding(binding)?,
        definition: definition.map(copy_definition).transpose()?,
        reference: original.reference.clone(),
        source: original.source.clone(),
    })?))
}

fn wrap(
    vm: &mut Vm,
    v: &Value,
    template: &Wrapped,
    depth: usize,
    active: &mut ActiveObjects,
) -> Result<Datum> {
    tick(vm, depth)?;
    if let Value::Symbol(name) = v {
        let Datum::Identifier(original) = template.datum.as_ref() else {
            unreachable!()
        };
        return wrap_identifier(vm, template, original, name);
    }
    Ok(match vm.heap.get_optional(v) {
        Some(Object::Syntax(_)) => Datum::Embedded(v.clone()),
        Some(Object::Pair(..) | Object::PagedPair) => {
            let mut spine = Vec::new();
            let mut items = Vec::new();
            let mut tail = v.clone();
            while let Some((car, cdr, _)) = vm.heap.pair_fields(&tail) {
                let car = car.clone();
                tick(vm, depth)?;
                matching::reserve_next_slot(vm, &mut spine)?;
                matching::reserve_next_slot(vm, &mut items)?;
                spine.push(enter(vm, active, &tail)?);
                items.push(wrap(vm, &car, template, depth + 1, active)?);
                tail = cdr;
            }
            let tail = if tail == Value::Nil {
                None
            } else {
                Some(syntax_box(wrap(vm, &tail, template, depth + 1, active)?)?)
            };
            for id in spine {
                active.remove(&id);
            }
            Datum::List(items, tail, template.datum.source().cloned())
        }
        Some(Object::Vector(input, _)) => {
            let count = input.len();
            let (id, mut items) = vector_workspace(vm, active, v, count)?;
            for index in 0..count {
                let Object::Vector(input, _) = vm.heap.get(v)? else {
                    unreachable!()
                };
                let element = input[index].clone();
                items.push(wrap(vm, &element, template, depth + 1, active)?);
            }
            active.remove(&id);
            Datum::Vector(items, template.datum.source().cloned())
        }
        Some(Object::String(chars, _)) => {
            vm.charge_work(chars.len() as u64)?;
            let bytes = chars.iter().map(|c| c.len_utf8()).sum::<usize>();
            crate::runtime_costs::reserve(vm, chars.len() as u64, bytes as u64)?;
            let mut text = String::new();
            text.try_reserve_exact(bytes)
                .map_err(|_| Error::allocation_failed("Syntax string allocation failed"))?;
            text.extend(chars);
            Datum::Literal(crate::Datum::String(text), None)
        }
        Some(Object::Bytevector(input, _)) => {
            let mut copy = matching::workspace(vm, input.len())?;
            copy.extend_from_slice(input);
            Datum::Literal(crate::Datum::Bytevector(copy), None)
        }
        _ if *v == Value::Nil => Datum::List(Vec::new(), None, None),
        _ => Datum::Embedded(v.clone()),
    })
}
fn child(vm: &mut Vm, d: &Datum, parent: &Wrapped) -> Result<Value> {
    if let Datum::Embedded(v) = d {
        return Ok(v.clone());
    }
    vm.reserve_syntax_children(core::slice::from_ref(d), None)?;
    let context = match d {
        Datum::Identifier(id) => id
            .reference
            .as_ref()
            .map(|r| r.context.clone())
            .unwrap_or_else(|| parent.context.clone()),
        _ => parent.context.clone(),
    };
    vm.heap.alloc(Object::Syntax(share(Wrapped {
        datum: share(d.try_copy(&vm.cancellation)?)?,
        context,
    })?))
}
pub(crate) fn share<T>(value: T) -> Result<triomphe::Arc<T>> {
    triomphe::Arc::try_new(value)
        .map_err(|_| Error::allocation_failed("Shared syntax allocation failed"))
}

fn identifier_buffer(capacity: usize) -> Result<String> {
    let mut text = String::new();
    text.try_reserve_exact(capacity)
        .map_err(|_| Error::allocation_failed("Syntax identifier text allocation failed"))?;
    Ok(text)
}

fn temporary_identifier(
    vm: &mut Vm,
    context: &triomphe::Arc<Context>,
    serial: u64,
) -> Result<Value> {
    use core::fmt::Write;
    use fallible_collections::FallibleBox;

    let owner = vm.roots.identity();
    let serial_digits = serial.ilog10() as usize + 1;
    let owner_digits = owner.checked_ilog10().unwrap_or(0) as usize + 1;
    let mut name = identifier_buffer("temporary-".len() + serial_digits)?;
    write!(name, "temporary-{serial}").expect("space for the decimal serial");
    let mut key = identifier_buffer("\0temporary/".len() + owner_digits + 1 + serial_digits)?;
    write!(key, "\0temporary/{owner}/{serial}").expect("space for the owner and serial");
    let mut binding = identifier_buffer(key.len())?;
    binding.push_str(&key);
    let id = <Box<_> as FallibleBox<_>>::try_new(Identifier {
        name,
        key,
        binding: IdentifierBinding::Unbound(binding),
        reference: None,
        definition: None,
        source: None,
    })
    .map_err(|_| Error::allocation_failed("Syntax identifier allocation failed"))?;
    vm.heap.alloc(Object::Syntax(share(Wrapped {
        datum: crate::syntax::share(Datum::Identifier(id))?,
        context: context.clone(),
    })?))
}

pub(crate) fn list_elements(vm: &mut Vm, v: &Value) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    scan_list(vm, v, Some(&mut out))?;
    Ok(out)
}

fn scan_list(vm: &mut Vm, v: &Value, mut output: Option<&mut Vec<Value>>) -> Result<usize> {
    let mut count = 0usize;
    let mut tail = v.clone();
    let mut active = ActiveObjects::default();
    loop {
        tick(vm, 0)?;
        if tail == Value::Nil {
            return Ok(count);
        }
        match vm.heap.get_optional(&tail) {
            Some(Object::Syntax(s)) => {
                let s = s.clone();
                enter(vm, &mut active, &tail)?;
                let mut node = s.datum.as_ref();
                loop {
                    let Datum::List(items, end, _) = node else {
                        return Err(assertion("Expected list syntax"));
                    };
                    count = count.checked_add(items.len()).ok_or_else(|| {
                        Error::try_message(ErrorKind::Resource, "Syntax list too long")
                    })?;
                    if let Some(out) = output.as_deref_mut() {
                        for item in items {
                            vm.charge_work(1)?;
                            matching::reserve_next_slot(vm, out)?;
                            out.push(child(vm, item, &s)?);
                        }
                    }
                    match end.as_deref() {
                        None => return Ok(count),
                        Some(Datum::Embedded(next)) => {
                            tail = next.clone();
                            break;
                        }
                        Some(next) => {
                            tick(vm, 0)?;
                            node = next;
                        }
                    }
                }
            }
            Some(Object::Pair(..) | Object::PagedPair) => {
                let (car, cdr, _) = vm.heap.pair_fields(&tail).expect("pair fields");
                enter(vm, &mut active, &tail)?;
                count = count.checked_add(1).ok_or_else(|| {
                    Error::try_message(ErrorKind::Resource, "Syntax list too long")
                })?;
                if let Some(out) = output.as_deref_mut() {
                    matching::reserve_next_slot(vm, out)?;
                    out.push(car.clone());
                }
                tail = cdr.clone();
            }
            _ => return Err(assertion("Expected proper syntax list")),
        }
    }
}
fn inferred_who(vm: &Vm, form: &Value) -> Result<Value> {
    let identifier_name = |value: &Value| match vm.heap.get_optional(value) {
        Some(Object::Syntax(s)) => match s.datum.as_ref() {
            Datum::Identifier(id) => Some(id.name.as_str()),
            _ => None,
        },
        _ => None,
    };
    let name = match vm.heap.get_optional(form) {
        Some(object) if object.is_pair() => vm
            .heap
            .pair_fields(form)
            .and_then(|(car, _, _)| identifier_name(car)),
        Some(Object::Syntax(s)) => match s.datum.as_ref() {
            Datum::Identifier(id) => Some(id.name.as_str()),
            Datum::List(items, _, _) => match items.first() {
                Some(Datum::Identifier(id)) => Some(id.name.as_str()),
                Some(Datum::Embedded(value)) => identifier_name(value),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    name.map_or(Ok(Value::Boolean(false)), |name| vm.import_symbol(name))
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, a: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &a)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, a: &[Value]) -> Result<Action> {
    if name == "%syntax-splice" {
        if a.len() != 1 {
            return Err(Error::try_message(
                ErrorKind::Arity,
                "Syntax splice requires one argument",
            ));
        }
        let items = list_elements(vm, &a[0]).map_err(|mut e| {
            if e.kind == ErrorKind::Assertion {
                e.kind = ErrorKind::Syntax;
            }
            e
        })?;
        return Action::return_values([vm.list(&items, Value::Nil, true)?]);
    }
    if INTERNAL.contains(&name) {
        return matching::call(vm, name, a);
    }
    let (min, max) = match name {
        "syntax-violation" => (3, 4),
        "datum->syntax" | "free-identifier=?" | "bound-identifier=?" => (2, 2),
        _ => (1, 1),
    };
    if a.len() < min || a.len() > max {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "Syntax procedure argument count mismatch",
        ));
    }
    let v = match name {
        "identifier?" => Value::Boolean(identifier(vm, &a[0]).is_ok()),
        "free-identifier=?" | "bound-identifier=?" => {
            let left = identifier(vm, &a[0])?;
            let right = identifier(vm, &a[1])?;
            let (Datum::Identifier(x), Datum::Identifier(y)) =
                (left.datum.as_ref(), right.datum.as_ref())
            else {
                unreachable!()
            };
            Value::Boolean(if name == "bound-identifier=?" {
                let bytes = x
                    .name
                    .len()
                    .min(y.name.len())
                    .saturating_add(x.key.len().min(y.key.len()))
                    .saturating_add(x.key.len().min(x.name.len()));
                vm.charge_work(1 + (bytes as u64).div_ceil(32))?;
                x.name == y.name
                    && left.context.input == right.context.input
                    && x.key == y.key
                    && (x.key == x.name || left.context.epoch == right.context.epoch)
            } else {
                let equal = free_identifiers_equal(vm, &left, &right)?;
                record_binding_uses(vm, [&left, &right])?;
                equal
            })
        }
        "syntax->datum" => strip(vm, &a[0], 0, &mut ActiveObjects::default())?,
        "datum->syntax" => {
            let template = identifier(vm, &a[0])?;
            if matches!(vm.heap.get_optional(&a[1]), Some(Object::Syntax(_))) {
                a[1].clone()
            } else {
                let datum = wrap(vm, &a[1], &template, 0, &mut ActiveObjects::default())?;
                vm.heap.alloc(Object::Syntax(share(Wrapped {
                    datum: crate::syntax::share(datum)?,
                    context: template.context.clone(),
                })?))?
            }
        }
        "generate-temporaries" => {
            let count = scan_list(vm, &a[0], None)?;
            let last = vm
                .syntax_temporary
                .checked_add(count as u64)
                .ok_or_else(|| {
                    Error::try_message(ErrorKind::Resource, "Syntax identity exhausted")
                })?;
            let mut result = matching::workspace(vm, count)?;
            if count == 0 {
                return Action::return_values([Value::Nil]);
            }
            let context = Context::default().shared(vm.heap.budget.as_ref())?;
            for serial in vm.syntax_temporary + 1..=last {
                vm.charge_work(1)?;
                result.push(temporary_identifier(vm, &context, serial)?);
            }
            let list = vm.list(&result, Value::Nil, true)?;
            let action = Action::return_values([list])?;
            vm.syntax_temporary = last;
            return Ok(action);
        }
        "make-variable-transformer" => {
            crate::primitives::check_procedure(vm, &a[0])?;
            vm.heap.alloc(Object::VariableTransformer(a[0].clone()))?
        }
        "syntax-violation" => {
            let mut who = a[0].clone();
            if !(who == Value::Boolean(false)
                || matches!(who, Value::Symbol(_))
                || matches!(vm.heap.get(&who), Ok(Object::String(..))))
                || !matches!(vm.heap.get(&a[1]), Ok(Object::String(..)))
            {
                return Err(assertion("Invalid syntax-violation who or message"));
            }
            if who == Value::Boolean(false) {
                who = inferred_who(vm, &a[2])?;
            }
            let syntax = vm.condition(
                "&syntax",
                return_bundle([
                    a[2].clone(),
                    a.get(3).cloned().unwrap_or(Value::Boolean(false)),
                ])?,
            )?;
            let message = vm.condition("&message", return_bundle([a[1].clone()])?)?;
            let parts = if who == Value::Boolean(false) {
                return_bundle([syntax, message])?
            } else {
                let who = vm.condition("&who", return_bundle([who])?)?;
                return_bundle([syntax, message, who])?
            };
            let condition = vm.compound_condition(parts)?;
            return Ok(Action::RaiseCoded(condition, ErrorKind::Syntax));
        }
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown syntax procedure",
            ));
        }
    };
    Action::return_values([v])
}
