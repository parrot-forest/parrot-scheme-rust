// 在独立源码副本的单元测试中使用。每次只在目标调用处临时收紧该 VM 的对象数上限。
extern crate std;

use crate::heap::Object;
use crate::{ErrorKind, RunState, Vm};
use core::cell::RefCell;
use core::panic::Location;
use std::collections::BTreeMap;
use std::vec::Vec;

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
        let key = (location.file(), location.line(), location.column(), variant(object));
        let count = active.visits.entry(key).or_default();
        *count += 1;
        if active.reject == Some((key, *count)) {
            active.denied = true;
            return true;
        }
        false
    })
}

fn execute(vm: &mut Vm, reject: Option<(Site, usize)>) -> (crate::Result<()>, Observation) {
    OBSERVATION.replace(Some(Observation { reject, ..Default::default() }));
    let result = loop {
        match vm.run_slice(256) {
            Ok(RunState::Yielded) => {}
            Ok(RunState::Complete(_)) => break Ok(()),
            #[cfg(feature = "std")]
            Ok(RunState::Waiting { .. }) => panic!("unexpected host wait in publication fixture"),
            Err(error) => break Err(error),
        }
    };
    (result, OBSERVATION.take().unwrap())
}

fn fixture(setup: &str, program: &str) -> Vm {
    let mut vm = Vm::default();
    vm.eval("(define published 'untouched)").unwrap();
    if !setup.is_empty() {
        vm.eval(setup).unwrap();
    }
    vm.start(program).unwrap();
    vm
}

fn check_case(name: &str, setup: &str, expr: &str, unchanged: &str, expected: &str) {
    let program = std::format!("(set! published {expr})");
    let mut control = fixture(setup, &program);
    let (result, baseline) = execute(&mut control, None);
    result.unwrap();
    assert_eq!(control.eval(expected).unwrap().values, ["#t"], "{name}: control");
    assert!(!baseline.visits.is_empty(), "{name}: no publications");
    for (site, count) in baseline.visits {
        let mut trials = Vec::from([1]);
        if count > 1 {
            trials.push(count);
        }
        for ordinal in trials {
            let mut vm = fixture(setup, &program);
            let (result, observed) = execute(&mut vm, Some((site, ordinal)));
            assert!(observed.denied, "{name}: {site:?} occurrence {ordinal} missing");
            let error = result.expect_err("publication refusal must propagate");
            assert_eq!(error.kind, ErrorKind::Resource, "{name}: {site:?} {error:?}");
            assert_eq!(vm.eval("published").unwrap().values, ["untouched"], "{name}: {site:?}");
            vm.try_collect_garbage().unwrap();
            assert_eq!(vm.eval(unchanged).unwrap().values, ["#t"], "{name}: {site:?} after refusal");
            vm.eval(&program).unwrap();
            assert_eq!(vm.eval(expected).unwrap().values, ["#t"], "{name}: {site:?} retry");
            std::println!("PROVEN\t{name}\t{}\t{}\t{}\t{}\t{ordinal}\t{count}", site.0, site.1, site.2, site.3);
        }
    }
}
