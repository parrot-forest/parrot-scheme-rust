use crate::compiler::{self, Function, Op};
use crate::heap::{COMPILED_FN_TAG, Object, SHARED_FN_TAG, SHARED_TAG, SharedHeap, Value};
use crate::name_table::NameTable;
use crate::vm::{Evaluation, Limits, RunState, Vm};
use crate::{EngineSecurityPolicy, Error, ErrorKind, LibrarySet, NativeLibrary, Result};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroUsize;
use sha2::{Digest, Sha256};

/// 构造只读跨 VM 共享模板（`VmTemplate`）的配置。
#[derive(Clone)]
pub struct VmTemplateConfig {
    pub libraries: LibrarySet,
    pub policy: EngineSecurityPolicy,
    pub native_libraries: Vec<NativeLibrary>,
    pub native_eol_separator: &'static str,
}

impl Default for VmTemplateConfig {
    fn default() -> Self {
        Self {
            libraries: LibrarySet::default(),
            policy: EngineSecurityPolicy::trusted_host(),
            native_libraries: Vec::new(),
            native_eol_separator: crate::HOST_LINE_SEPARATOR,
        }
    }
}

impl VmTemplateConfig {
    /// 按安全策略构造共享模板配置（自动同步 `policy.allowed_libraries`）。
    pub fn with_policy(policy: EngineSecurityPolicy) -> Self {
        let libraries = policy.allowed_libraries.clone();
        Self {
            libraries,
            policy,
            native_libraries: Vec::new(),
            native_eol_separator: crate::HOST_LINE_SEPARATOR,
        }
    }
}

/// VM 构造模式开关：
/// - `Isolated`：保留原有行为，每个 VM 独立构建堆与 bootstrap（嵌入式 / MCU 默认）。
/// - `Shared`：基于不可变 `VmTemplate` 零 bootstrap 求值启动（Parrot 服务端默认）。
#[derive(Clone)]
pub enum VmMode {
    Isolated(LibrarySet),
    Shared(triomphe::Arc<VmTemplate>),
}

/// 进程级不可变只读共享镜像（`Send + Sync`，`no_std + alloc` 兼容，零 `unsafe`）。
pub(crate) struct SharedImage {
    pub(crate) libraries: LibrarySet,
    pub(crate) policy: triomphe::Arc<EngineSecurityPolicy>,
    pub(crate) native_eol: crate::codecs::Eol,
    pub(crate) heap: triomphe::Arc<SharedHeap>,
    pub(crate) functions: alloc::boxed::Box<[Function]>,
    pub(crate) standard_env: Value,
    pub(crate) user_root_env: Value,
    pub(crate) eof: Value,
    pub(crate) codecs: [Value; 3],
    pub(crate) native_transcoder: Value,
    pub(crate) condition_types: NameTable<Value>,
    pub(crate) realm: compiler::Realm,
    pub(crate) native_libraries: Vec<NativeLibrary>,
    pub(crate) native_functions: crate::native::Registrations,
}

/// 可跨线程、跨 Actor 零拷贝复用的不可变 VM 启动模板。
#[derive(Clone)]
pub struct VmTemplate {
    pub(crate) image: triomphe::Arc<SharedImage>,
    pub(crate) fingerprint: [u8; 32],
}

/// 已通过编译、宏展开、结构校验与 `EngineSecurityPolicy` 字节码白名单校验的只读共享程序。
#[derive(Clone)]
pub struct CompiledProgram {
    pub(crate) template_fingerprint: [u8; 32],
    pub(crate) source_sha256: [u8; 32],
    pub(crate) functions: triomphe::Arc<[Function]>,
    pub(crate) direct_functions: Option<triomphe::Arc<[Function]>>,
    pub(crate) instructions: usize,
    pub(crate) realm: compiler::Realm,
    pub(crate) initializers: BTreeMap<usize, usize>,
    pub(crate) shareable: bool,
}

impl core::fmt::Debug for VmTemplate {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VmTemplate")
            .field("shared_objects", &self.image.heap.objects.len())
            .field("shared_functions", &self.image.functions.len())
            .field("mode", &self.image.policy.mode)
            .finish()
    }
}

impl core::fmt::Debug for CompiledProgram {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CompiledProgram")
            .field("functions", &self.functions.len())
            .field("instructions", &self.instructions)
            .field("shareable", &self.shareable)
            .finish()
    }
}

impl CompiledProgram {
    pub fn template_fingerprint(&self) -> [u8; 32] {
        self.template_fingerprint
    }

    pub fn source_sha256(&self) -> [u8; 32] {
        self.source_sha256
    }

    pub fn instruction_count(&self) -> usize {
        self.instructions
    }

    pub fn is_shareable(&self) -> bool {
        self.shareable
    }
}

impl VmTemplate {
    /// 一次构建并冻结标准库、原语、条件类型、编解码器与预注册原生库，供任意数量 VM 零拷贝复用。
    pub fn try_new(config: VmTemplateConfig) -> Result<Self> {
        let effective_libraries = if config.policy.is_trusted() {
            config.libraries.clone()
        } else {
            config.policy.allowed_libraries.clone()
        };
        let native_eol = crate::codecs::Eol::from_separator(config.native_eol_separator);
        let mut vm = Vm::build(Limits::default(), effective_libraries.clone(), None, native_eol)?;
        for lib in &config.native_libraries {
            vm.add_native_library(lib.clone())?;
        }
        vm.apply_security_policy(config.policy.clone())?;
        vm.try_collect_garbage()?;

        let fingerprint = compute_fingerprint(
            &effective_libraries,
            &config.policy,
            &config.native_libraries,
            config.native_eol_separator,
        );

        let image = freeze_vm_into_shared_image(vm, effective_libraries, config.policy, native_eol)?;
        let image = triomphe::Arc::try_new(image)
            .map_err(|_| Error::allocation_failed("Shared VM template allocation failed"))?;
        Ok(Self { image, fingerprint })
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    pub fn libraries(&self) -> &LibrarySet {
        &self.image.libraries
    }

    pub fn security_policy(&self) -> &EngineSecurityPolicy {
        &self.image.policy
    }

    /// 冻结对象槽数（用于监控与诊断）。
    pub fn shared_object_count(&self) -> usize {
        self.image.heap.objects.len()
    }

    /// 冻结字节码函数数（用于监控与诊断）。
    pub fn shared_function_count(&self) -> usize {
        self.image.functions.len()
    }

    /// 基于当前模板一次性编译脚本（含可选额外 R6RS 库源码），产出可跨 VM 零拷贝共享的 `CompiledProgram`。
    pub fn compile(&self, name: &str, source: &str) -> Result<CompiledProgram> {
        self.compile_with_libraries(name, source, &[])
    }

    /// 基于当前模板及封闭的多库源码集合编译共享程序。
    pub fn compile_with_libraries(
        &self,
        name: &str,
        source: &str,
        extra_libraries: &[(&str, &str)],
    ) -> Result<CompiledProgram> {
        if self.image.policy.mode == crate::SecurityMode::DataOnly {
            return Err(crate::security::security_error(
                "security:profile-denied: compilation is forbidden in L0 DATA_ONLY mode",
            ));
        }
        let limits = self.image.policy.apply_to_limits(&Limits::default());
        let cancellation = crate::Cancellation::try_new()?;
        let mut library_locations = Vec::new();
        for &(lib_name, lib_src) in extra_libraries {
            if !self.image.policy.allow_user_libraries {
                return Err(crate::security::security_error(
                    "security:library-denied: user libraries are disabled by security policy",
                ));
            }
            let rname = crate::source_name::copy_name_text(lib_name)?;
            let mut reader = crate::DatumReader::with_cancellation(
                rname,
                lib_src,
                limits.clone(),
                cancellation.clone(),
            )?;
            let forms = reader.read_all()?;
            library_locations
                .try_reserve(forms.len())
                .map_err(|_| Error::allocation_failed("Library forms allocation failed"))?;
            library_locations.extend(forms);
        }

        let rname = crate::source_name::copy_name_text(name)?;
        let mut reader = crate::DatumReader::with_cancellation(
            rname,
            source,
            limits.clone(),
            cancellation.clone(),
        )?;
        let locations = reader.read_all()?;

        let mut expansion = compiler::Expansion::with_token(cancellation);
        expansion.locations = locations;
        expansion.library_set = self.image.libraries.clone();
        expansion.native_eol = self.image.native_eol;
        expansion.security = Some(self.image.policy.clone());
        if self.image.policy.allows_native_host() {
            expansion.native_functions = self.image.native_functions.clone();
        }

        let program = crate::arithmetic_slice::finish(compiler::compile_libraries_sliced(
            &limits,
            &library_locations,
            &mut expansion,
            &self.image.native_libraries,
            NonZeroUsize::MAX,
        ))?;

        let shareable = expansion.used == 0;
        let mut h = Sha256::new();
        h.update(source.as_bytes());
        for &(lib_name, lib_src) in extra_libraries {
            h.update([0]);
            h.update(lib_name.as_bytes());
            h.update([0]);
            h.update(lib_src.as_bytes());
        }
        let source_sha256: [u8; 32] = h.finalize().into();

        let has_syntax_plan = program.functions.iter().any(|f| {
            f.code
                .iter()
                .any(|op| matches!(op, Op::SyntaxPlan(_) | Op::InvokeLibrary { .. }))
        });
        let direct_functions = if program.initializers.is_empty() && !has_syntax_plan {
            let cancel = crate::Cancellation::try_new()?;
            let mut tagged = Vec::new();
            tagged
                .try_reserve_exact(program.functions.len())
                .map_err(|_| Error::allocation_failed("Direct compiled table allocation failed"))?;
            for f in &program.functions {
                let mut f_copy = f.clone();
                for op in f_copy.code.try_as_mut_slice(&cancel)? {
                    match op {
                        Op::Closure(target)
                        | Op::BindValues {
                            function: target, ..
                        } => {
                            *target |= COMPILED_FN_TAG;
                        }
                        _ => {}
                    }
                }
                tagged.push(f_copy);
            }
            Some(triomphe::Arc::from_iter(tagged))
        } else {
            None
        };

        let functions = triomphe::Arc::from_iter(program.functions);
        Ok(CompiledProgram {
            template_fingerprint: self.fingerprint,
            source_sha256,
            functions,
            direct_functions,
            instructions: program.instructions,
            realm: program.realm,
            initializers: program.initializers,
            shareable,
        })
    }
}

fn compute_fingerprint(
    libraries: &LibrarySet,
    policy: &EngineSecurityPolicy,
    native_libraries: &[NativeLibrary],
    native_eol_separator: &str,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(policy.policy_digest());
    for name in libraries.try_names().unwrap_or_default() {
        h.update((name.len() as u32).to_le_bytes());
        h.update(name.as_bytes());
    }
    h.update([0xfe]);
    for lib in native_libraries {
        h.update((lib.name().len() as u32).to_le_bytes());
        h.update(lib.name().as_bytes());
        for &v in lib.version() {
            h.update(v.to_le_bytes());
        }
        for (export, _) in lib.declarations() {
            h.update((export.len() as u32).to_le_bytes());
            h.update(export.as_bytes());
        }
    }
    h.update([0xfd]);
    h.update(native_eol_separator.as_bytes());
    h.finalize().into()
}

fn freeze_vm_into_shared_image(
    mut vm: Vm,
    libraries: LibrarySet,
    policy: EngineSecurityPolicy,
    native_eol: crate::codecs::Eol,
) -> Result<SharedImage> {
    // 1. 从全部根出发广度优先遍历，收集可达对象与函数
    let mut obj_map: BTreeMap<usize, usize> = BTreeMap::new();
    let mut fn_map: BTreeMap<usize, usize> = BTreeMap::new();
    let mut obj_queue: VecDeque<usize> = VecDeque::new();
    let mut fn_queue: VecDeque<usize> = VecDeque::new();

    let enqueue_val = |v: &Value, q: &mut VecDeque<usize>, map: &mut BTreeMap<usize, usize>| {
        if let Value::Object(id) = v {
            if (*id & SHARED_TAG) == 0 && !map.contains_key(id) {
                let next = map.len();
                map.insert(*id, next);
                q.push_back(*id);
            }
        }
    };

    enqueue_val(&vm.standard, &mut obj_queue, &mut obj_map);
    enqueue_val(&vm.global, &mut obj_queue, &mut obj_map);
    enqueue_val(&vm.eof, &mut obj_queue, &mut obj_map);
    for c in &vm.codecs {
        enqueue_val(c, &mut obj_queue, &mut obj_map);
    }
    enqueue_val(&vm.native_transcoder, &mut obj_queue, &mut obj_map);
    for (_, v) in vm.control.condition_types.iter() {
        enqueue_val(v, &mut obj_queue, &mut obj_map);
    }

    let mut obj_order: Vec<usize> = Vec::new();
    let mut fn_order: Vec<usize> = Vec::new();

    while !obj_queue.is_empty() || !fn_queue.is_empty() {
        while let Some(old_id) = obj_queue.pop_front() {
            obj_order
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Template freeze order allocation failed"))?;
            obj_order.push(old_id);
            if (old_id & crate::heap::PAGE_TAG) != 0 {
                let (car, cdr, _) = vm
                    .heap
                    .pair_fields(&Value::Object(old_id))
                    .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing paged pair"))?;
                let car = car.clone();
                enqueue_val(&car, &mut obj_queue, &mut obj_map);
                enqueue_val(&cdr, &mut obj_queue, &mut obj_map);
                continue;
            }
            let obj = vm.heap.get(&Value::Object(old_id))?;
            // Freeze Audit：绝不允许任何会话可变对象进入跨 VM 共享镜像
            match obj {
                Object::Port(_)
                | Object::Hashtable(_)
                | Object::Promise { .. }
                | Object::Continuation(_)
                | Object::ReaderToken(_)
                | Object::PortPosition { .. }
                | Object::PagedPair => {
                    return Err(Error::try_message(
                        ErrorKind::State,
                        "Mutable or session object cannot be frozen into VmTemplate",
                    ));
                }
                Object::Closure { function, env } => {
                    if (*function & SHARED_FN_TAG) == 0 && !fn_map.contains_key(function) {
                        let next = fn_map.len();
                        fn_map.insert(*function, next);
                        fn_queue.push_back(*function);
                    }
                    enqueue_val(env, &mut obj_queue, &mut obj_map);
                }
                Object::CaseClosure(items)
                | Object::Condition(items)
                | Object::Record(_, items) => {
                    if let Object::Record(rtd, _) = obj {
                        enqueue_val(rtd, &mut obj_queue, &mut obj_map);
                    }
                    for item in items {
                        enqueue_val(item, &mut obj_queue, &mut obj_map);
                    }
                }
                Object::Env { parent, bindings } => {
                    if let Some(p) = parent {
                        enqueue_val(p, &mut obj_queue, &mut obj_map);
                    }
                    for (_, binding) in bindings.iter() {
                        if let Some(val) = binding {
                            enqueue_val(val, &mut obj_queue, &mut obj_map);
                        }
                    }
                }
                Object::LexicalEnv { parent, slots, .. } => {
                    enqueue_val(parent, &mut obj_queue, &mut obj_map);
                    for val in slots.iter().flatten() {
                        enqueue_val(val, &mut obj_queue, &mut obj_map);
                    }
                }
                Object::Pair(car, cdr, _) => {
                    enqueue_val(car, &mut obj_queue, &mut obj_map);
                    enqueue_val(cdr, &mut obj_queue, &mut obj_map);
                }
                Object::Vector(slots, _) => {
                    for item in slots.iter() {
                        enqueue_val(item, &mut obj_queue, &mut obj_map);
                    }
                }
                Object::RecordType(rt) => {
                    if let Some(p) = &rt.parent {
                        enqueue_val(p, &mut obj_queue, &mut obj_map);
                    }
                }
                Object::ConstructorDescriptor {
                    rtd,
                    parent,
                    protocol,
                } => {
                    enqueue_val(rtd, &mut obj_queue, &mut obj_map);
                    if let Some(p) = parent {
                        enqueue_val(p, &mut obj_queue, &mut obj_map);
                    }
                    if let Some(p) = protocol {
                        enqueue_val(p, &mut obj_queue, &mut obj_map);
                    }
                }
                Object::Native(native) => {
                    native.visit_values(|v| enqueue_val(v, &mut obj_queue, &mut obj_map));
                }
                Object::VariableTransformer(inner) => {
                    enqueue_val(inner, &mut obj_queue, &mut obj_map);
                }
                Object::Transcoder(t) => {
                    enqueue_val(&t.codec, &mut obj_queue, &mut obj_map);
                }
                Object::Enumeration { universe, .. } => {
                    enqueue_val(universe, &mut obj_queue, &mut obj_map);
                }
                Object::Number(_)
                | Object::String(_, _)
                | Object::Bytevector(_, _)
                | Object::Eof
                | Object::Codec(_)
                | Object::HostReference(_)
                | Object::EvaluationEnvironment(_)
                | Object::Syntax(_)
                | Object::SyntaxPlan(_) => {}
            }
        }
        while let Some(old_fn) = fn_queue.pop_front() {
            fn_order
                .try_reserve(1)
                .map_err(|_| Error::allocation_failed("Template function order failed"))?;
            fn_order.push(old_fn);
            for op in vm.function(old_fn).code.iter() {
                match op {
                    Op::Closure(target)
                    | Op::BindValues {
                        function: target, ..
                    }
                    | Op::InvokeLibrary {
                        function: Some(target),
                        ..
                    } => {
                        if (*target & SHARED_FN_TAG) == 0 && !fn_map.contains_key(target) {
                            let next = fn_map.len();
                            fn_map.insert(*target, next);
                            fn_queue.push_back(*target);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let remap_val = |v: &mut Value| {
        if let Value::Object(id) = v {
            if let Some(&new_idx) = obj_map.get(id) {
                *id = new_idx | SHARED_TAG;
            }
        }
    };
    let remap_fn = |id: &mut usize| {
        if let Some(&new_idx) = fn_map.get(id) {
            *id = new_idx | SHARED_FN_TAG;
        }
    };

    // 2. 提取并重映射全部冻结对象
    let mut frozen_objects: Vec<Object> = Vec::new();
    frozen_objects
        .try_reserve_exact(obj_order.len())
        .map_err(|_| Error::allocation_failed("Shared heap allocation failed"))?;
    for old_id in obj_order {
        let mut obj = if (old_id & crate::heap::PAGE_TAG) != 0 {
            let (car, cdr, _) = vm
                .heap
                .pair_fields(&Value::Object(old_id))
                .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing paged pair"))?;
            Object::Pair(car.clone(), cdr, false)
        } else {
            vm.heap
                .extract_slot(old_id)
                .ok_or_else(|| Error::try_message(ErrorKind::State, "Missing live object"))?
        };
        match &mut obj {
            Object::Closure { function, env } => {
                remap_fn(function);
                remap_val(env);
            }
            Object::CaseClosure(items) | Object::Condition(items) => {
                for item in items {
                    remap_val(item);
                }
            }
            Object::Record(rtd, items) => {
                remap_val(rtd);
                for item in items {
                    remap_val(item);
                }
            }
            Object::Env { parent, bindings } => {
                if let Some(p) = parent {
                    remap_val(p);
                }
                bindings.remap_values(|v| remap_val(v));
            }
            Object::LexicalEnv { parent, slots, .. } => {
                remap_val(parent);
                for val in slots.iter_mut().flatten() {
                    remap_val(val);
                }
            }
            Object::Pair(car, cdr, mutable) => {
                remap_val(car);
                remap_val(cdr);
                *mutable = false;
            }
            Object::String(_, mutable) | Object::Bytevector(_, mutable) => {
                *mutable = false;
            }
            Object::Vector(slots, mutable) => {
                slots.remap_values(|v| remap_val(v));
                *mutable = false;
            }
            Object::RecordType(rt) => {
                if let Some(p) = &mut rt.parent {
                    remap_val(p);
                }
            }
            Object::ConstructorDescriptor {
                rtd,
                parent,
                protocol,
            } => {
                remap_val(rtd);
                if let Some(p) = parent {
                    remap_val(p);
                }
                if let Some(p) = protocol {
                    remap_val(p);
                }
            }
            Object::Native(native) => {
                native.remap_values(|v| remap_val(v));
            }
            Object::VariableTransformer(inner) => {
                remap_val(inner);
            }
            Object::Transcoder(t) => {
                remap_val(&mut t.codec);
            }
            Object::Enumeration { universe, .. } => {
                remap_val(universe);
            }
            _ => {}
        }
        frozen_objects.push(obj);
    }

    // 3. 提取并重映射全部冻结字节码函数
    let cancel = crate::Cancellation::try_new()?;
    let mut frozen_functions: Vec<Function> = Vec::new();
    frozen_functions
        .try_reserve_exact(fn_order.len())
        .map_err(|_| Error::allocation_failed("Shared function table allocation failed"))?;
    for old_fn in fn_order {
        let mut func = core::mem::take(&mut vm.functions[old_fn]);
        for op in func.code.try_as_mut_slice(&cancel)? {
            match op {
                Op::Closure(target)
                | Op::BindValues {
                    function: target, ..
                }
                | Op::InvokeLibrary {
                    function: Some(target),
                    ..
                } => remap_fn(target),
                _ => {}
            }
        }
        frozen_functions.push(func);
    }

    // 4. 重映射根引用与条件类型表
    let mut standard_env = vm.standard.clone();
    remap_val(&mut standard_env);
    let mut user_root_env = vm.global.clone();
    remap_val(&mut user_root_env);
    let mut eof = vm.eof.clone();
    remap_val(&mut eof);
    let mut codecs = vm.codecs.clone();
    for c in &mut codecs {
        remap_val(c);
    }
    let mut native_transcoder = vm.native_transcoder.clone();
    remap_val(&mut native_transcoder);

    let mut condition_types = NameTable::new();
    for (k, v) in vm.control.condition_types.iter() {
        let mut remapped = v.clone();
        remap_val(&mut remapped);
        condition_types.try_set_with_hint(
            String::from(k.as_str()),
            remapped,
            vm.control.condition_types.len(),
            "Shared condition table allocation failed",
        )?;
    }

    let shared_heap = triomphe::Arc::try_new(SharedHeap {
        objects: frozen_objects.into_boxed_slice(),
    })
    .map_err(|_| Error::allocation_failed("Shared heap Arc allocation failed"))?;

    let policy = triomphe::Arc::try_new(policy)
        .map_err(|_| Error::allocation_failed("Shared policy Arc allocation failed"))?;
    Ok(SharedImage {
        libraries,
        policy,
        native_eol,
        heap: shared_heap,
        functions: frozen_functions.into_boxed_slice(),
        standard_env,
        user_root_env,
        eof,
        codecs,
        native_transcoder,
        condition_types,
        realm: vm.realm.clone(),
        native_libraries: core::mem::take(&mut vm.native_libraries),
        native_functions: core::mem::take(&mut vm.native_functions),
    })
}

impl Vm {
    /// 基于不可变共享模板零 bootstrap 求值构造高性能 VM。
    pub fn from_template(template: &VmTemplate, limits: Limits) -> Result<Self> {
        let image = template.image.clone();
        let effective_limits = image.policy.apply_to_limits(&limits);
        Self::assemble_from_shared(image, effective_limits, None)
    }

    /// 基于共享模板与原生执行域构造高性能 VM。
    pub fn from_template_in_domain(
        template: &VmTemplate,
        limits: Limits,
        domain: crate::NativeExecutionDomain,
    ) -> Result<Self> {
        let image = template.image.clone();
        let effective_limits = image.policy.apply_to_limits(&limits);
        Self::assemble_from_shared(image, effective_limits, Some(domain))
    }

    /// 统一双模式入口：嵌入式选 `VmMode::Isolated`，Parrot 高性能共享选 `VmMode::Shared`。
    pub fn from_mode(mode: &VmMode, limits: Limits) -> Result<Self> {
        match mode {
            VmMode::Isolated(libraries) => Self::with_libraries(limits, libraries.clone()),
            VmMode::Shared(template) => Self::from_template(template, limits),
        }
    }

    /// 直接启动通过 `VmTemplate::compile` 预编译的只读共享程序（免词法、解析、宏展开与校验）。
    pub fn start_compiled(&mut self, program: &CompiledProgram) -> Result<()> {
        self.check_submission()?;
        let Some(shared) = &self.shared else {
            return Err(Error::try_message(
                ErrorKind::State,
                "start_compiled requires a VM constructed from VmTemplate",
            ));
        };
        let expected_fp = compute_fingerprint(
            &shared.libraries,
            &self.security,
            &shared.native_libraries,
            match shared.native_eol {
                crate::codecs::Eol::CrLf => "\r\n",
                crate::codecs::Eol::Cr => "\r",
                _ => "\n",
            },
        );
        if program.template_fingerprint != expected_fp {
            return Err(crate::security::security_error(
                "security:cache-mismatch: compiled program does not match VM template or security policy",
            ));
        }
        if let Some(direct) = &program.direct_functions {
            let can_direct = match &self.compiled_code {
                None => true,
                Some(existing) => triomphe::Arc::ptr_eq(existing, direct),
            };
            if can_direct {
                return self.start_direct_compiled(direct.clone());
            }
        }
        let prog = compiler::Program::from_compiled(
            program.functions.iter().cloned().collect(),
            program.instructions,
            program.realm.clone(),
            program.initializers.clone(),
            self.cancellation.clone(),
            self.heap.budget.clone(),
            Some(self.security.clone()),
        );
        self.start_prebuilt_program(prog)
    }

    /// 同步执行通过 `VmTemplate::compile` 预编译的共享程序并返回结果。
    pub fn eval_compiled(&mut self, program: &CompiledProgram) -> Result<Evaluation> {
        self.start_compiled(program)?;
        loop {
            match self.run_slice(4096)? {
                RunState::Complete(evaluation) => return Ok(evaluation),
                RunState::Yielded => {}
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => {
                    return Err(Error::try_message(
                        ErrorKind::Unsupported,
                        "Asynchronous host call requires run_slice driver",
                    ));
                }
            }
        }
    }
}

/// 跨线程 / 跨 Actor 复用的有界 LRU 编译缓存统计信息。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompiledCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub entries: usize,
    pub capacity: usize,
}

type CacheKey = ([u8; 32], [u8; 32]);
type CacheEntry = (u64, triomphe::Arc<CompiledProgram>);

struct CacheState {
    capacity: usize,
    tick: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
    entries: BTreeMap<CacheKey, CacheEntry>,
}

/// 进程级线程安全有界 LRU `CompiledProgram` 缓存（`no_std + alloc` 兼容，零 `unsafe`）。
/// 缓存键强制包含 `(template_fingerprint, source_sha256)`，杜绝跨安全策略或跨库配置缓存击穿。
pub struct CompiledCache {
    state: spin::Mutex<CacheState>,
}

impl CompiledCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            state: spin::Mutex::new(CacheState {
                capacity: capacity.max(1),
                tick: 0,
                hits: 0,
                misses: 0,
                evictions: 0,
                entries: BTreeMap::new(),
            }),
        }
    }

    pub fn get_or_compile(
        &self,
        template: &VmTemplate,
        name: &str,
        source: &str,
    ) -> Result<triomphe::Arc<CompiledProgram>> {
        self.get_or_compile_with_libraries(template, name, source, &[])
    }

    pub fn get_or_compile_with_libraries(
        &self,
        template: &VmTemplate,
        name: &str,
        source: &str,
        extra_libraries: &[(&str, &str)],
    ) -> Result<triomphe::Arc<CompiledProgram>> {
        let mut h = Sha256::new();
        h.update(source.as_bytes());
        for &(lib_name, lib_src) in extra_libraries {
            h.update([0]);
            h.update(lib_name.as_bytes());
            h.update([0]);
            h.update(lib_src.as_bytes());
        }
        let source_sha256: [u8; 32] = h.finalize().into();
        let key = (template.fingerprint(), source_sha256);

        {
            let mut guard = self.state.lock();
            let tick = guard.tick.wrapping_add(1);
            if let Some((last_used, prog)) = guard.entries.get_mut(&key) {
                *last_used = tick;
                let cloned = prog.clone();
                guard.tick = tick;
                guard.hits += 1;
                return Ok(cloned);
            }
            guard.misses += 1;
        }

        let compiled = template.compile_with_libraries(name, source, extra_libraries)?;
        let shareable = compiled.is_shareable();
        let arc = triomphe::Arc::try_new(compiled)
            .map_err(|_| Error::allocation_failed("Compiled cache Arc allocation failed"))?;

        if shareable {
            let mut guard = self.state.lock();
            guard.tick = guard.tick.wrapping_add(1);
            let tick = guard.tick;
            if guard.entries.len() >= guard.capacity && !guard.entries.contains_key(&key) {
                if let Some(oldest_key) = guard
                    .entries
                    .iter()
                    .min_by_key(|(_, (t, _))| *t)
                    .map(|(k, _)| *k)
                {
                    guard.entries.remove(&oldest_key);
                    guard.evictions += 1;
                }
            }
            guard.entries.insert(key, (tick, arc.clone()));
        }
        Ok(arc)
    }

    pub fn stats(&self) -> CompiledCacheStats {
        let guard = self.state.lock();
        CompiledCacheStats {
            hits: guard.hits,
            misses: guard.misses,
            evictions: guard.evictions,
            entries: guard.entries.len(),
            capacity: guard.capacity,
        }
    }

    pub fn len(&self) -> usize {
        self.state.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        self.state.lock().entries.clear();
    }
}

impl Default for CompiledCache {
    fn default() -> Self {
        Self::new(256)
    }
}
