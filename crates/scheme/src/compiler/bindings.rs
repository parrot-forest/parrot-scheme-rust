use super::*;

impl Compiler<'_> {
    pub(super) fn compile_parallel_bindings(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(error("Binding form requires bindings and body"));
        }
        let bindings = args[0].proper()?;
        if bindings.len() > 128 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Binding count limit exceeded",
            ));
        }
        let params = Self::binding_parameters(bindings)?;
        let nesting = self.nesting;
        self.at_nesting(nesting + 2, |compiler| {
            let id = compiler.prepare_parameter_scope(params, None)?;
            compiler.finish_closure(f, id, &args[1..])
        })?;
        self.call_with_initializers(f, bindings, tail, depth)
    }

    fn binding_parameters(bindings: &[Datum]) -> Result<Vec<String>> {
        let mut params = Vec::new();
        params
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::allocation_failed("Cannot retain let parameters"))?;
        for binding in bindings {
            let pair = binding.proper()?;
            if pair.len() != 2 {
                return Err(error("Invalid let binding"));
            }
            params.push(symbol(&pair[0])?);
        }
        Ok(params)
    }

    fn call_with_initializers(
        &mut self,
        f: usize,
        bindings: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        let nesting = self.nesting;
        for binding in bindings {
            // binding_parameters already checked each pair before compiling the body.
            let value = &binding.proper()?[1];
            self.at_nesting(nesting + 1, |compiler| {
                compiler.expr(f, value, false, depth + 1)
            })?;
        }
        self.emit(f, Op::Call(bindings.len(), tail))?;
        Ok(())
    }

    pub(super) fn compile_named_bindings(
        &mut self,
        f: usize,
        args: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        if args.len() < 3 {
            return Err(error("Named let requires body"));
        }
        let name = symbol(&args[0])?;
        let bindings = args[1].proper()?;
        let params = Self::binding_parameters(bindings)?;
        let nesting = self.nesting;
        let thunk = self.push_function_slot()?;
        self.push_scope([crate::syntax::identifier_text(&name)?])?;
        let result = (|| {
            self.emit(
                thunk,
                Op::Declare(crate::syntax::identifier_text(self.slot_ref(&name))?),
            )?;
            self.at_nesting(nesting + 3, |compiler| {
                let id = compiler.prepare_parameter_scope(params, None)?;
                compiler.finish_closure(thunk, id, &args[2..])
            })?;
            self.emit(
                thunk,
                Op::Initialize(crate::syntax::identifier_text(self.slot_ref(&name))?),
            )?;
            self.emit(thunk, Op::Pop)?;
            self.at_nesting(nesting + 4, |compiler| {
                let id = compiler.prepare_parameter_scope(Vec::new(), None)?;
                compiler.finish_closure(thunk, id, &[Datum::Symbol(name, None)])
            })?;
            self.emit(thunk, Op::Call(0, true))?;
            self.emit(thunk, Op::Return)?;
            Ok(())
        })();
        self.pop_scope();
        result?;
        self.emit(f, Op::Closure(thunk))?;
        self.emit(f, Op::Call(0, false))?;
        self.call_with_initializers(f, bindings, tail, depth)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile_recursive_bindings(
        &mut self,
        f: usize,
        scope: Vec<String>,
        bindings: &[(&str, &Datum)],
        body: &[Datum],
        tail: bool,
        depth: usize,
        sequential: bool,
    ) -> Result<()> {
        let id = self.push_function_slot()?;
        self.push_scope(scope)?;
        for &(name, _) in bindings {
            self.emit(id, Op::Declare(self.try_slot(name)?))?;
        }
        let nesting = self.nesting;
        if sequential {
            for &(name, value) in bindings {
                self.at_nesting(nesting + 3, |compiler| {
                    compiler.expr(id, value, false, depth + 1)
                })?;
                self.emit(id, Op::Initialize(self.try_slot(name)?))?;
                self.emit(id, Op::Pop)?;
            }
        } else {
            for &(_, value) in bindings {
                self.at_nesting(nesting + 1, |compiler| {
                    compiler.expr(id, value, false, depth + 1)
                })?;
            }
            for &(name, _) in bindings.iter().rev() {
                self.emit(id, Op::Initialize(self.try_slot(name)?))?;
                self.emit(id, Op::Pop)?;
            }
        }
        let result = self.at_nesting(nesting + if sequential { 4 } else { 3 }, |compiler| {
            compiler.body(id, body, true)
        });
        self.pop_scope();
        result?;
        self.emit(id, Op::Return)?;
        self.emit(f, Op::Closure(id))?;
        self.emit(f, Op::Call(0, tail))?;
        Ok(())
    }

    pub(super) fn at_nesting<T>(
        &mut self,
        nesting: usize,
        action: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if nesting > 256 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Compilation nesting limit exceeded",
            ));
        }
        let previous = core::mem::replace(&mut self.nesting, nesting);
        let result = action(self);
        self.nesting = previous;
        result
    }

    // 将作用域和参数的分配留在准备阶段，递归编译主体时不再保留这些栈帧。
    fn prepare_sequential_functions(
        &mut self,
        bindings: &[(&str, &Datum)],
        nesting: usize,
    ) -> Result<Vec<usize>> {
        let mut functions = Vec::new();
        functions
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::allocation_failed("Cannot retain sequential binding functions"))?;
        for (index, &(name, _)) in bindings.iter().enumerate() {
            self.expansion_tick()?;
            self.at_nesting(nesting + 2 * index + 2, |_| Ok(()))?;
            let id = self.push_function_slot()?;
            self.push_scope([crate::syntax::identifier_text(name)?])?;
            self.functions[id].params =
                super::single_item(self.try_slot(name)?, "Cannot allocate let* formal")?;
            self.push_scope(BTreeSet::new())?;
            functions.push(id);
        }
        Ok(functions)
    }

    // 迭代生成闭包，独立保留JVM合成application/lambda的嵌套额度。
    pub(super) fn compile_sequential_bindings(
        &mut self,
        f: usize,
        bindings: &[(&str, &Datum)],
        body: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        let scopes = self.scopes.len();
        let nesting = self.nesting;
        let result = (|| {
            let functions = self.prepare_sequential_functions(bindings, nesting)?;
            let last = self.push_function_slot()?;
            self.push_scope(BTreeSet::new())?;
            self.at_nesting(nesting + 2 * bindings.len() + 2, |compiler| {
                compiler.body(last, body, true)
            })?;
            self.emit(last, Op::Return)?;
            self.pop_scope();
            let parent = functions.last().copied().unwrap_or(f);
            self.emit(parent, Op::Closure(last))?;
            self.emit(
                parent,
                Op::Call(0, if bindings.is_empty() { tail } else { true }),
            )?;
            for index in (0..functions.len()).rev() {
                let id = functions[index];
                self.emit(id, Op::Return)?;
                self.pop_scope();
                self.pop_scope();
                let parent = if index == 0 { f } else { functions[index - 1] };
                self.emit(parent, Op::Closure(id))?;
                self.at_nesting(nesting + 2 * index + 1, |compiler| {
                    compiler.expr(parent, bindings[index].1, false, depth + 1)
                })?;
                self.emit(parent, Op::Call(1, if index == 0 { tail } else { true }))?;
            }
            Ok(())
        })();
        while self.scopes.len() > scopes {
            self.pop_scope();
        }
        result
    }

    pub(super) fn compile_sequential_values(
        &mut self,
        f: usize,
        bindings: &[Datum],
        body: &[Datum],
        tail: bool,
        depth: usize,
    ) -> Result<()> {
        let scopes = self.scopes.len();
        let nesting = self.nesting;
        let result = (|| {
            let mut parent = f;
            for (index, binding) in bindings.iter().enumerate() {
                self.expansion_tick()?;
                let pair = binding.proper()?;
                if pair.len() != 2 {
                    return Err(error("Invalid values binding"));
                }
                self.at_nesting(
                    nesting
                        .saturating_add(index.saturating_mul(2))
                        .saturating_add(2),
                    |compiler| compiler.expr(parent, &pair[1], false, depth + 1),
                )?;
                let mut names = Vec::new();
                let rest = match &pair[0] {
                    formal if formal.as_symbol().is_some() => Some(symbol(formal)?),
                    Datum::List(fixed, rest, _) => {
                        for name in fixed {
                            names.push(symbol(name)?);
                        }
                        rest.as_deref().map(symbol).transpose()?
                    }
                    _ => return Err(error("Invalid values formals")),
                };
                for name in names.iter().chain(rest.iter()) {
                    syntax_rules::copy_work::text(self, name)?;
                }
                self.push_scope(names.iter().chain(rest.iter()).cloned())?;
                let mut slots = Vec::new();
                syntax_rules::copy_work::reserve_slots(self, &mut slots, names.len())?;
                let slot = |name: &String| -> Result<String> {
                    let value = self.slot_ref(name);
                    syntax_rules::copy_work::text(self, value)?;
                    Ok(value.into())
                };
                for name in &names {
                    slots.push(slot(name)?);
                }
                let group = (slots, rest.as_ref().map(slot).transpose()?);
                let id = self.push_function_slot()?;
                self.emit(
                    parent,
                    Op::BindValues {
                        function: id,
                        groups: self.share_value_groups(vec![group])?,
                        tail: if index == 0 { tail } else { true },
                    },
                )?;
                if parent != f {
                    self.emit(parent, Op::Return)?;
                }
                self.push_scope(BTreeSet::new())?;
                parent = id;
            }
            let last = self.push_function_slot()?;
            self.emit(parent, Op::Closure(last))?;
            self.emit(
                parent,
                Op::Call(0, if bindings.is_empty() { tail } else { true }),
            )?;
            if parent != f {
                self.emit(parent, Op::Return)?;
            }
            self.push_scope(BTreeSet::new())?;
            self.at_nesting(
                nesting
                    .saturating_add(bindings.len().saturating_mul(2))
                    .saturating_add(2),
                |compiler| compiler.body(last, body, true),
            )?;
            self.emit(last, Op::Return)?;
            Ok(())
        })();
        while self.scopes.len() > scopes {
            self.pop_scope();
        }
        result
    }
}
