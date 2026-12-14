// 在独立源码副本的单元测试中使用。每次只在目标调用处临时收紧该 VM 的对象数上限。
extern crate std;

use crate::heap::Object;
use crate::{ErrorKind, RunState, Vm};
use crate::{HostType, LibrarySet, Limits};
use core::cell::RefCell;
use core::panic::Location;
use std::collections::BTreeMap;

type Site = (&'static str, u32, u32, &'static str);

#[derive(Default)]
struct Observation {
    visits: BTreeMap<Site, usize>,
    reject: Option<(Site, usize)>,
    denied: bool,
}

std::thread_local! {
    static OBSERVATION: RefCell<Option<Observation>> = const { RefCell::new(None) };
}

pub(crate) fn reject(location: &'static Location<'static>, object: &Object) -> bool {
    OBSERVATION.with_borrow_mut(|state| {
        let Some(active) = state.as_mut() else {
            return false;
        };
        let key = (
            location.file(),
            location.line(),
            location.column(),
            variant(object),
        );
        let count = active.visits.entry(key).or_default();
        *count += 1;
        if active.reject == Some((key, *count)) {
            active.denied = true;
            return true;
        }
        false
    })
}

fn observe<T>(reject: Option<(Site, usize)>, operation: impl FnOnce() -> T) -> (T, Observation) {
    assert!(
        OBSERVATION
            .replace(Some(Observation {
                reject,
                ..Default::default()
            }))
            .is_none()
    );
    let value = operation();
    (value, OBSERVATION.take().unwrap())
}

fn check_refusals(name: &str, baseline: Observation, mut trial: impl FnMut(Site, usize)) {
    assert!(!baseline.visits.is_empty(), "{name}: no publications");
    for (site, count) in baseline.visits {
        let mut run = |ordinal| {
            trial(site, ordinal);
            std::println!(
                "PROVEN\t{name}\t{}\t{}\t{}\t{}\t{ordinal}\t{count}",
                site.0,
                site.1,
                site.2,
                site.3
            );
        };
        run(1);
        if count > 1 {
            run(count);
        }
    }
}

fn assert_resource<T>(
    result: crate::Result<T>,
    observation: Observation,
    site: Site,
    ordinal: usize,
) {
    assert!(observation.denied, "{site:?}: missing occurrence {ordinal}");
    let error = result.err().expect("publication refusal must propagate");
    assert_eq!(
        error.kind,
        ErrorKind::Resource,
        "{site:?} occurrence {ordinal}: {error:?}"
    );
}

fn execute(
    vm: &mut Vm,
    program: &str,
    include_submission: bool,
    refuse: Option<(Site, usize)>,
) -> (crate::Result<()>, Observation) {
    if !include_submission {
        vm.start(program).unwrap();
    }
    observe(refuse, || {
        if include_submission {
            vm.start(program)?;
        }
        loop {
            match vm.run_slice(256)? {
                RunState::Yielded => {}
                RunState::Complete(_) => return Ok(()),
                #[cfg(feature = "std")]
                RunState::Waiting { .. } => panic!("unexpected host wait in publication fixture"),
            }
        }
    })
}

// 为有 OS 和无 OS 配置提供相同的空文件系统，文件条件不依赖构建机目录。
struct EmptyFiles;

impl crate::FileSystem for EmptyFiles {
    fn open(
        &self,
        _: &str,
        _: crate::FileOptions,
    ) -> crate::FileResult<std::boxed::Box<dyn crate::FileHandle>> {
        Err(crate::FileError {
            kind: crate::FileErrorKind::NotFound,
            message: "missing probe file".into(),
        })
    }

    fn exists(&self, _: &str) -> crate::FileResult<bool> {
        Ok(false)
    }

    fn delete(&self, _: &str) -> crate::FileResult<()> {
        Err(crate::FileError {
            kind: crate::FileErrorKind::NotFound,
            message: "missing probe file".into(),
        })
    }
}

fn fixture(setup: &str) -> Vm {
    let mut vm = Vm::default();
    vm.set_filesystem(Some(std::sync::Arc::new(EmptyFiles)))
        .unwrap();
    vm.eval("(define published 'untouched)").unwrap();
    if !setup.is_empty() {
        vm.eval(setup).unwrap();
    }
    vm
}

fn check_case(
    name: &str,
    setup: &str,
    expr: &str,
    unchanged: &str,
    expected: &str,
    submission: bool,
) {
    let program = std::format!("(set! published {expr})");
    let mut control = fixture(setup);
    let (result, baseline) = execute(&mut control, &program, submission, None);
    result.unwrap();
    assert_eq!(
        control.eval(expected).unwrap().values,
        ["#t"],
        "{name}: control"
    );
    check_refusals(name, baseline, |site, ordinal| {
        let mut vm = fixture(setup);
        let (result, observed) = execute(&mut vm, &program, submission, Some((site, ordinal)));
        assert_resource(result, observed, site, ordinal);
        assert_eq!(
            vm.eval("published").unwrap().values,
            ["untouched"],
            "{name}: {site:?}"
        );
        vm.try_collect_garbage().unwrap();
        assert_eq!(
            vm.eval(unchanged).unwrap().values,
            ["#t"],
            "{name}: {site:?} after refusal"
        );
        vm.eval(&program).unwrap();
        assert_eq!(
            vm.eval(expected).unwrap().values,
            ["#t"],
            "{name}: {site:?} retry"
        );
    });
}

fn check_build(name: &str, libraries: LibrarySet) {
    let build = || Vm::with_libraries(Limits::default(), libraries.clone());
    let mut existing = Vm::default();
    existing.eval("(define x 37)").unwrap();
    let (control, baseline) = observe(None, build);
    assert_eq!(control.unwrap().eval("(+ 17 25)").unwrap().values, ["42"]);
    check_refusals(name, baseline, |site, ordinal| {
        let (result, observed) = observe(Some((site, ordinal)), build);
        assert_resource(result, observed, site, ordinal);
        existing.try_collect_garbage().unwrap();
        assert_eq!(existing.eval("(+ x 5)").unwrap().values, ["42"]);
        let mut retry = build().unwrap();
        retry.try_collect_garbage().unwrap();
        assert_eq!(retry.eval("(+ 17 25)").unwrap().values, ["42"]);
    });
}

#[test]
fn case_build_full() {
    check_build("build_full", LibrarySet::default());
}

#[test]
fn case_build_base() {
    check_build("build_base", LibrarySet::only(&[]).unwrap());
}

#[test]
fn case_library_batch() {
    let first = usize::MAX - 1;
    let second = usize::MAX;
    let entries = BTreeMap::from([(first, 0), (second, 0)]);
    let install = |vm: &mut Vm| vm.install_library_initializers(&entries, 0, 0);
    let mut control = Vm::default();
    let (result, baseline) = observe(None, || install(&mut control));
    result.unwrap();
    assert_eq!(baseline.visits.values().copied().sum::<usize>(), 2);
    check_refusals("library_batch", baseline, |site, ordinal| {
        let mut vm = Vm::default();
        let live = vm.heap.live;
        let (result, observed) = observe(Some((site, ordinal)), || install(&mut vm));
        assert_resource(result, observed, site, ordinal);
        for id in entries.keys() {
            assert!(!vm.control.library_initializers.contains_key(id));
        }
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.heap.live, live);
        install(&mut vm).unwrap();
        vm.try_collect_garbage().unwrap();
        for id in entries.keys() {
            let closure = vm.control.library_initializers.get(id).unwrap();
            assert!(
                matches!(vm.heap.get(closure), Ok(Object::Closure { function: 0, env }) if *env == vm.global)
            );
        }
        let after = vm.heap.live;
        install(&mut vm).unwrap();
        assert_eq!(vm.heap.live, after);
    });
}

#[test]
fn case_library_fallback() {
    let id = usize::MAX;
    let invoke = |vm: &mut Vm| vm.invoke_library(id, Some(0));
    let mut control = Vm::default();
    let (result, baseline) = observe(None, || invoke(&mut control));
    assert!(result.unwrap());
    check_refusals("library_fallback", baseline, |site, ordinal| {
        let mut vm = Vm::default();
        let frames = vm.control.frames.len();
        let (result, observed) = observe(Some((site, ordinal)), || invoke(&mut vm));
        assert_resource(result, observed, site, ordinal);
        assert!(!vm.library_states.contains_key(&id));
        assert_eq!(vm.control.frames.len(), frames);
        assert!(vm.control.pending.is_none());
        vm.try_collect_garbage().unwrap();
        assert!(invoke(&mut vm).unwrap());
        let (procedure, args) = vm.control.pending.as_ref().unwrap();
        assert!(args.is_empty());
        assert!(
            matches!(vm.heap.get(procedure), Ok(Object::Closure { function: 0, env }) if *env == vm.global)
        );
        vm.complete_library_initialization(id).unwrap();
        assert!(!invoke(&mut vm).unwrap());
    });
}

#[test]
fn case_host_reference() {
    let ty = HostType::<u32>::new("publication-ref").unwrap();
    let source = ty.wrap(42).unwrap();
    let mut control = Vm::default();
    let (root, baseline) = observe(None, || control.import_reference(source.clone()));
    assert_eq!(control.export_reference(&root.unwrap()).unwrap(), source);
    check_refusals("host_reference", baseline, |site, ordinal| {
        let mut vm = Vm::default();
        let old = ty.wrap(7).unwrap();
        let kept = vm.import_reference(old.clone()).unwrap();
        let (result, observed) = observe(Some((site, ordinal)), || {
            vm.import_reference(source.clone())
        });
        assert_resource(result, observed, site, ordinal);
        vm.try_collect_garbage().unwrap();
        assert_eq!(vm.export_reference(&kept).unwrap(), old);
        let root = vm.import_reference(source.clone()).unwrap();
        vm.try_collect_garbage().unwrap();
        let recovered = vm.export_reference(&root).unwrap();
        assert_eq!(recovered, source);
        assert_eq!(*ty.unwrap(&recovered).unwrap(), 42);
    });
}
