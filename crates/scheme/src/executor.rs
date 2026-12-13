use crate::{
    Cancellation, Engine, EngineConfig, Error, ErrorKind, Evaluation, Fiber, FiberState, Result,
};
use alloc::{
    boxed::Box,
    collections::VecDeque,
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::{fmt, time::Duration};
use std::sync::{Condvar, Mutex, MutexGuard};
use triomphe::Arc as FallibleArc;

pub type ExecutionScope = Box<dyn FnOnce(&Fiber) -> Result<()> + Send>;
pub type Enrollment = Box<dyn FnOnce(&Fiber) -> Result<ExecutionScope> + Send>;
#[derive(Clone, Debug)]
pub enum AwaitError {
    Timeout,
    Cancelled,
    Failure(Error),
    State(Error),
}
impl fmt::Display for AwaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("Execution wait timed out"),
            Self::Cancelled => f.write_str("Execution cancelled before start"),
            Self::Failure(error) | Self::State(error) => error.fmt(f),
        }
    }
}
impl core::error::Error for AwaitError {}
struct TaskState {
    cancelled: bool,
    outcome: Option<core::result::Result<Evaluation, AwaitError>>,
}
struct Task {
    state: Mutex<TaskState>,
    done: Condvar,
    cancellation: Cancellation,
    control: Weak<Control>,
    submission: Mutex<Option<Submission>>,
    budget: u64,
}
struct Submission {
    source: String,
    arguments: Vec<String>,
    enrollment: Option<Enrollment>,
}
struct State {
    queue: VecDeque<FallibleArc<Task>>,
    pauses: Vec<(FallibleArc<ExecutionPause>, bool)>,
    closed: bool,
    terminated: bool,
    failure: Option<Error>,
    owner: Option<std::thread::ThreadId>,
    tasks: Vec<FallibleArc<Task>>,
}
impl State {
    fn pause_index(&self, task: &FallibleArc<Task>) -> Option<usize> {
        self.pauses
            .iter()
            .position(|(p, _)| FallibleArc::ptr_eq(&p.task, task))
    }
    fn next_runnable(&self) -> Option<usize> {
        self.queue
            .iter()
            .position(|t| self.pause_index(t).is_none())
    }
    fn stop(&mut self, failure: Option<Error>) {
        self.closed = true;
        if self.failure.is_none() {
            self.failure = failure;
        }
        for task in &self.tasks {
            task.cancellation.cancel();
        }
    }
}
struct Control {
    state: Mutex<State>,
    work: Condvar,
    signal: crate::wake::Signal,
    capacity: usize,
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}
fn bounds(duration: Duration) -> Result<()> {
    if duration.as_nanos() > (i64::MAX / 4) as u128 {
        Err(Error::try_message(
            ErrorKind::Range,
            "Wait exceeds monotonic clock range",
        ))
    } else {
        Ok(())
    }
}
impl Control {
    fn notify(&self) {
        self.signal.notify();
        self.work.notify_all();
    }
    fn check_wait(&self) -> Result<()> {
        if lock(&self.state).owner == Some(std::thread::current().id()) {
            Err(Error::try_message(
                ErrorKind::State,
                "Executor owner cannot wait on itself",
            ))
        } else {
            Ok(())
        }
    }
    fn stop(&self, failure: Option<Error>) {
        lock(&self.state).stop(failure);
        self.notify();
    }
}
/// 可跨线程共享的提交与取消句柄；语言派发和清理始终发生在唯一 owner 上。
#[derive(Clone)]
pub struct Execution(FallibleArc<Task>);

/// 同一次请求共享回执。恢复或执行终止后，该回执失效。
pub struct ExecutionPause {
    task: FallibleArc<Task>,
}
impl ExecutionPause {
    fn index(&self, state: &State) -> Option<usize> {
        if state.closed || self.task.cancellation.is_cancelled() {
            return None;
        }
        state
            .pauses
            .iter()
            .position(|(p, _)| core::ptr::eq(p.as_ref(), self))
    }
    pub fn await_paused(&self, maximum: Duration) -> Result<bool> {
        let Some(control) = self.task.control.upgrade() else {
            return Ok(false);
        };
        control.check_wait()?;
        bounds(maximum)?;
        let started = std::time::Instant::now();
        let mut state = lock(&control.state);
        while let Some(i) = self.index(&state) {
            if state.pauses[i].1 {
                return Ok(true);
            }
            let remaining = maximum.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                break;
            }
            state = control
                .work
                .wait_timeout(state, remaining)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        Ok(false)
    }
    pub fn resume(&self) -> bool {
        let Some(control) = self.task.control.upgrade() else {
            return false;
        };
        let mut state = lock(&control.state);
        let Some(i) = self.index(&state) else {
            return false;
        };
        state.pauses.swap_remove(i);
        control.notify();
        true
    }
}
impl Execution {
    pub fn request_pause(&self) -> Result<FallibleArc<ExecutionPause>> {
        let unavailable = || {
            Error::try_message(
                ErrorKind::State,
                "Execution is closing, cancelled or finished",
            )
        };
        let control = self.0.control.upgrade().ok_or_else(unavailable)?;
        let mut state = lock(&control.state);
        if state.closed
            || self.0.cancellation.is_cancelled()
            || !state.tasks.iter().any(|t| FallibleArc::ptr_eq(t, &self.0))
        {
            return Err(unavailable());
        }
        if let Some(i) = state.pause_index(&self.0) {
            return Ok(state.pauses[i].0.clone());
        }
        let queued = state.queue.iter().any(|t| FallibleArc::ptr_eq(t, &self.0));
        state
            .pauses
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Execution pause allocation failed"))?;
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_execution_pause_arc_failure() {
            return Err(Error::allocation_failed(
                "Execution pause allocation failed",
            ));
        }
        let receipt = FallibleArc::try_new(ExecutionPause {
            task: self.0.clone(),
        })
        .map_err(|_| Error::allocation_failed("Execution pause allocation failed"))?;
        state.pauses.push((receipt.clone(), queued));
        control.notify();
        Ok(receipt)
    }
    pub fn is_finished(&self) -> bool {
        lock(&self.0.state).outcome.is_some()
    }
    pub fn is_cancellation_requested(&self) -> bool {
        self.0.cancellation.is_cancelled()
    }
    pub fn cancel(&self) -> bool {
        let mut state = lock(&self.0.state);
        if state.outcome.is_some() || state.cancelled || self.0.cancellation.is_cancelled() {
            return false;
        }
        state.cancelled = true;
        self.0.cancellation.cancel();
        if let Some(control) = self.0.control.upgrade() {
            let mut admission = lock(&control.state);
            if let Some(i) = admission.pause_index(&self.0) {
                admission.pauses.swap_remove(i);
            }
            control.notify();
        }
        true
    }
    pub fn wait(&self, maximum: Duration) -> core::result::Result<Evaluation, AwaitError> {
        if let Some(control) = self.0.control.upgrade() {
            control.check_wait().map_err(AwaitError::State)?;
        }
        bounds(maximum).map_err(AwaitError::State)?;
        let started = std::time::Instant::now();
        let mut state = lock(&self.0.state);
        loop {
            if let Some(outcome) = &state.outcome {
                return match outcome {
                    Ok(value) => value.try_clone().map_err(AwaitError::Failure),
                    Err(AwaitError::Failure(failure)) => {
                        Err(AwaitError::Failure(failure.diagnostic_copy()))
                    }
                    Err(AwaitError::State(failure)) => {
                        Err(AwaitError::State(failure.diagnostic_copy()))
                    }
                    Err(AwaitError::Timeout) => Err(AwaitError::Timeout),
                    Err(AwaitError::Cancelled) => Err(AwaitError::Cancelled),
                };
            }
            let remaining = maximum.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(AwaitError::Timeout);
            }
            state = self
                .0
                .done
                .wait_timeout(state, remaining)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

pub struct SchemeExecutor {
    control: Arc<Control>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    budget: u64,
}
impl SchemeExecutor {
    pub fn new(
        config: EngineConfig,
        capacity: usize,
        parallelism: usize,
        slice: u64,
    ) -> Result<Self> {
        Self::with_libraries(
            config,
            crate::LibrarySet::default(),
            capacity,
            parallelism,
            slice,
        )
    }
    pub fn with_libraries(
        config: EngineConfig,
        libraries: crate::LibrarySet,
        capacity: usize,
        parallelism: usize,
        slice: u64,
    ) -> Result<Self> {
        if capacity == 0
            || capacity > 256
            || parallelism == 0
            || parallelism > capacity
            || parallelism > 4
            || slice == 0
            || slice > 1_000_000
        {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Invalid executor capacity, parallelism or slice",
            ));
        }
        let signal = crate::wake::Signal::try_engine_new()?;
        let control = <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Control {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                pauses: Vec::new(),
                closed: false,
                terminated: false,
                failure: None,
                owner: None,
                tasks: Vec::new(),
            }),
            work: Condvar::new(),
            signal,
            capacity,
        })
        .map_err(|_| Error::allocation_failed("Executor control allocation failed"))?;
        let control: Arc<Control> = Arc::from(control);
        let owner = control.clone();
        let budget = config.limits.instructions;
        let worker = std::thread::Builder::new()
            .name("parrot-scheme-owner".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || dispatch(owner, config, libraries, parallelism, slice))
            .map_err(Error::host)?;
        Ok(Self {
            control,
            worker: Mutex::new(Some(worker)),
            budget,
        })
    }
    pub fn submit(&self, source: &str) -> Result<Execution> {
        self.submit_task(source, self.budget, None, None)
    }
    pub fn submit_with(
        &self,
        source: &str,
        budget: u64,
        arguments: Vec<String>,
        enrollment: Option<Enrollment>,
    ) -> Result<Execution> {
        self.submit_task(source, budget, Some(arguments), enrollment)
    }
    fn submit_task(
        &self,
        source: &str,
        budget: u64,
        arguments: Option<Vec<String>>,
        enrollment: Option<Enrollment>,
    ) -> Result<Execution> {
        if budget == 0 {
            return Err(Error::try_message(
                ErrorKind::Range,
                "Execution budget must be positive",
            ));
        }
        if let Some(arguments) = &arguments {
            crate::programs::validate(arguments)?;
        }
        let mut state = lock(&self.control.state);
        if state.closed || state.tasks.len() >= self.control.capacity {
            return Err(Error::try_message(
                ErrorKind::State,
                "Executor closed or admission capacity exhausted",
            ));
        }
        let allocation_failure =
            |_| Error::allocation_failed("Executor submission allocation failed");
        let arguments = if let Some(arguments) = arguments {
            arguments
        } else {
            crate::programs::named_arguments("embedded.ss")?
        };
        let mut owned_source = String::new();
        owned_source
            .try_reserve_exact(source.len())
            .map_err(allocation_failure)?;
        owned_source.push_str(source);
        state.tasks.try_reserve(1).map_err(allocation_failure)?;
        state.queue.try_reserve(1).map_err(allocation_failure)?;
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_executor_task_arc_failure() {
            return Err(Error::allocation_failed("Executor task allocation failed"));
        }
        let task = FallibleArc::try_new(Task {
            state: Mutex::new(TaskState {
                cancelled: false,
                outcome: None,
            }),
            done: Condvar::new(),
            cancellation: Cancellation::try_new()?,
            control: Arc::downgrade(&self.control),
            submission: Mutex::new(Some(Submission {
                source: owned_source,
                arguments,
                enrollment,
            })),
            budget,
        })
        .map_err(|_| Error::allocation_failed("Executor task allocation failed"))?;
        state.tasks.push(task.clone());
        state.queue.push_back(task.clone());
        self.control.notify();
        Ok(Execution(task))
    }
    pub fn close(&self) {
        self.control.stop(None);
    }
    pub fn termination_failure(&self) -> Option<Error> {
        lock(&self.control.state)
            .failure
            .as_ref()
            .map(Error::diagnostic_copy)
    }
    pub fn await_termination(&self, maximum: Duration) -> Result<bool> {
        self.control.check_wait()?;
        bounds(maximum)?;
        let started = std::time::Instant::now();
        let mut state = lock(&self.control.state);
        while !state.terminated {
            let remaining = maximum.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Ok(false);
            }
            state = self
                .control
                .work
                .wait_timeout(state, remaining)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        drop(state);
        if let Some(worker) = lock(&self.worker).take() {
            worker.join().map_err(crate::pending::fatal_panic)?;
        }
        Ok(true)
    }
}
impl Drop for SchemeExecutor {
    fn drop(&mut self) {
        self.close();
    }
}

struct Active {
    task: FallibleArc<Task>,
    fiber: Fiber,
    scope: Option<ExecutionScope>,
}
fn publish(task: &Task, outcome: core::result::Result<Evaluation, AwaitError>) {
    // Release queued source and enrollment captures on the owner before publication.
    let submission = lock(&task.submission).take();
    drop(submission);
    let mut state = lock(&task.state);
    if state.outcome.is_some() {
        return;
    }
    if let Some(control) = task.control.upgrade() {
        let mut admission = lock(&control.state);
        admission
            .tasks
            .retain(|other| !core::ptr::eq(FallibleArc::as_ptr(other), task));
        admission
            .pauses
            .retain(|(receipt, _)| !core::ptr::eq(receipt.task.as_ref(), task));
        if let Err(AwaitError::Failure(failure)) = &outcome {
            if failure.kind == ErrorKind::Fatal {
                admission.stop(Some(failure.diagnostic_copy()));
            }
        }
        control.notify();
    }
    state.outcome = Some(outcome);
    task.done.notify_all();
}
fn protected<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
        .unwrap_or_else(|panic| Err(crate::pending::fatal_panic(panic)))
}
fn complete(mut active: Active, mut result: Result<Evaluation>) {
    if let Some(scope) = active.scope.take() {
        if let Err(error) = protected(|| scope(&active.fiber)) {
            result = crate::error::merge_cleanup(result, Err(error));
        }
    }
    publish(&active.task, result.map_err(AwaitError::Failure));
}
fn dispatch(
    control: Arc<Control>,
    config: EngineConfig,
    libraries: crate::LibrarySet,
    parallelism: usize,
    slice: u64,
) {
    lock(&control.state).owner = Some(std::thread::current().id());
    let mut engine = match Engine::try_with_work_signal(config, control.signal.clone(), libraries) {
        Ok(engine) => engine,
        Err(failure) => {
            control.stop(Some(failure));
            finish_dispatch(&control);
            return;
        }
    };
    let mut active: Vec<Active> = Vec::new();
    let outcome =
        protected(|| dispatch_loop(&control, &mut engine, &mut active, parallelism, slice));
    if let Err(failure) = outcome {
        control.stop(Some(failure.diagnostic_copy()));
        for item in active.drain(..) {
            let _ = protected(|| item.fiber.close());
            let _ = protected(|| {
                complete(item, Err(failure.diagnostic_copy()));
                Ok(())
            });
        }
        let _ = protected(|| engine.close());
    }
    finish_dispatch(&control);
}

fn finish_dispatch(control: &Arc<Control>) {
    // 即使 owner 内部意外 panic，也必须唤醒所有已接收任务的等待者。
    let (tasks, failure) = {
        let mut state = lock(&control.state);
        // Every queued task also belongs to the outstanding registry until publication.
        state.queue.clear();
        (
            core::mem::take(&mut state.tasks),
            state.failure.as_ref().map(Error::diagnostic_copy),
        )
    };
    for task in tasks {
        publish(
            &task,
            Err(failure
                .as_ref()
                .map(Error::diagnostic_copy)
                .map_or(AwaitError::Cancelled, AwaitError::Failure)),
        );
    }
    lock(&control.state).terminated = true;
    control.notify();
}
fn dispatch_loop(
    control: &Control,
    engine: &mut Engine,
    active: &mut Vec<Active>,
    parallelism: usize,
    slice: u64,
) -> Result<()> {
    loop {
        let observed = control.signal.generation();
        let stopping = lock(&control.state).closed;
        if stopping {
            let queue = {
                let mut state = lock(&control.state);
                core::mem::take(&mut state.queue)
            };
            for item in active.drain(..) {
                let cleanup = item.fiber.close();
                let result = crate::error::merge_cleanup(item.fiber.result(), cleanup);
                complete(item, result);
            }
            if let Err(error) = engine.close() {
                control.stop(Some(error));
            }
            for task in queue {
                let failure = lock(&control.state)
                    .failure
                    .as_ref()
                    .map(Error::diagnostic_copy);
                publish(
                    &task,
                    Err(failure.map_or(AwaitError::Cancelled, AwaitError::Failure)),
                );
            }
            return Ok(());
        }
        loop {
            let mut state = lock(&control.state);
            let Some(i) = state
                .queue
                .iter()
                .position(|t| t.cancellation.is_cancelled())
            else {
                break;
            };
            let task = state.queue.remove(i).expect("queued cancelled task");
            drop(state);
            publish(&task, Err(AwaitError::Cancelled));
        }
        while active.len() < parallelism && !lock(&control.state).closed {
            let task = {
                let mut state = lock(&control.state);
                state.next_runnable().and_then(|i| state.queue.remove(i))
            };
            let Some(task) = task else {
                break;
            };
            if task.cancellation.is_cancelled() {
                publish(&task, Err(AwaitError::Cancelled));
                continue;
            }
            {
                let state = lock(&task.state);
                if state.outcome.is_some() {
                    continue;
                }
            }
            let mut submission = lock(&task.submission).take().expect("queued task payload");
            let fiber = match protected(|| {
                engine.start_with(
                    &submission.source,
                    task.budget,
                    task.cancellation.clone(),
                    core::mem::take(&mut submission.arguments),
                )
            }) {
                Ok(fiber) => fiber,
                Err(error) => {
                    drop(submission);
                    publish(&task, Err(AwaitError::Failure(error)));
                    continue;
                }
            };
            let enrollment = submission.enrollment.take();
            drop(submission);
            let scope = match enrollment
                .map(|enrollment| protected(|| enrollment(&fiber)))
                .transpose()
            {
                Ok(scope) => scope,
                Err(error) => {
                    let failure =
                        crate::error::merge_cleanup::<()>(Err(error), fiber.close()).unwrap_err();
                    complete(
                        Active {
                            task,
                            fiber,
                            scope: None,
                        },
                        Err(failure),
                    );
                    continue;
                }
            };
            if active.try_reserve(1).is_err() {
                let failure = crate::error::merge_cleanup::<()>(
                    Err(Error::allocation_failed(
                        "Active execution storage unavailable",
                    )),
                    fiber.close(),
                )
                .unwrap_err();
                complete(Active { task, fiber, scope }, Err(failure));
                continue;
            }
            active.push(Active { task, fiber, scope });
        }
        let mut index = 0;
        let mut runnable = false;
        while index < active.len() && !lock(&control.state).closed {
            let item = &active[index];
            let mut quantum = slice;
            {
                let mut state = lock(&control.state);
                if let Some(i) = state.pause_index(&item.task) {
                    if !item.task.cancellation.is_cancelled() {
                        if item.fiber.pending_operation().is_none() {
                            if !state.pauses[i].1 {
                                state.pauses[i].1 = true;
                                control.work.notify_all();
                            }
                            index += 1;
                            continue;
                        }
                        quantum = 1;
                    }
                }
            }
            let outcome = item.fiber.dispatch_slice(quantum, true);
            match outcome {
                Ok(state) if !state.is_terminal() => {
                    runnable |= state != FiberState::Waiting;
                    index += 1;
                }
                _ => {
                    let item = active.remove(index);
                    let result = item.fiber.result();
                    complete(item, result);
                }
            }
        }
        if !runnable {
            let mut nearest = active
                .iter()
                .filter_map(|item| item.fiber.pending_operation())
                .map(|token| token.remaining())
                .min();
            if active
                .iter()
                .any(|item| item.fiber.cancellation().needs_poll())
            {
                nearest = Some(
                    nearest
                        .unwrap_or(Duration::from_millis(10))
                        .min(Duration::from_millis(10)),
                );
            }
            let should_wait = {
                let state = lock(&control.state);
                !state.closed && (active.len() >= parallelism || state.next_runnable().is_none())
            };
            if should_wait {
                control.signal.wait(observed, nearest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn pause_during_callback_retires_inline_completion_before_next_instruction() {
        let (send, receive) = mpsc::sync_channel(1);
        let (release, proceed) = mpsc::sync_channel(1);
        let proceed = Mutex::new(proceed);
        let function = crate::NativeFunction::asynchronous(0, 0, move |cx, _| {
            let token = cx.pending(WAIT, || Ok(()), || Ok(()))?;
            send.send(token.clone()).unwrap();
            lock(&proceed).recv_timeout(WAIT).unwrap();
            Ok(crate::HostOutcome::Pending(token))
        })
        .unwrap();
        let config = EngineConfig {
            native_libraries: alloc::vec![
                crate::NativeLibrary::new(
                    "test pause",
                    alloc::vec![1],
                    alloc::collections::BTreeMap::from([("wait".into(), function)])
                )
                .unwrap()
            ],
            ..Default::default()
        };
        let executor = SchemeExecutor::new(config, 1, 1, 4096).unwrap();
        let task = executor
            .submit("(import (rnrs) (test pause)) (if (wait) 42 0)")
            .unwrap();
        let token = receive.recv_timeout(WAIT).unwrap();
        let pause = task.request_pause().unwrap();
        assert!(
            token
                .succeed(alloc::vec![crate::Datum::Boolean(true)])
                .unwrap()
        );
        release.send(()).unwrap();
        assert!(pause.await_paused(WAIT).unwrap());
        assert!(!task.is_finished());
        assert!(pause.resume());
        assert_eq!(task.wait(WAIT).unwrap().values, ["42"]);
    }

    #[test]
    fn event_wake_suspends_owner_without_a_millisecond_timer() {
        let (sent, received) = mpsc::sync_channel(1);
        let function = crate::NativeFunction::asynchronous(0, 0, move |context, _| {
            let token = context.pending(Duration::from_secs(30), || Ok(()), || Ok(()))?;
            sent.send(token.clone()).unwrap();
            Ok(crate::HostOutcome::Pending(token))
        })
        .unwrap();
        let config = EngineConfig {
            native_libraries: alloc::vec![
                crate::NativeLibrary::new(
                    "test wake",
                    alloc::vec![1],
                    alloc::collections::BTreeMap::from([("wait".into(), function)])
                )
                .unwrap()
            ],
            ..Default::default()
        };
        let executor = SchemeExecutor::new(config, 4, 2, 128).unwrap();
        let execution = executor
            .submit("(import (rnrs) (test wake)) (wait)")
            .unwrap();
        let token = received.recv_timeout(WAIT).unwrap();
        let before = executor.control.signal.waits();
        let callback = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            assert!(
                token
                    .succeed(alloc::vec![crate::Datum::Boolean(true)])
                    .unwrap()
            );
        });
        assert_eq!(execution.wait(WAIT).unwrap().values, ["#t"]);
        assert!(executor.control.signal.waits() - before <= 2);
        callback.join().unwrap();
        executor.close();
        assert!(executor.await_termination(WAIT).unwrap());
    }

    #[test]
    fn late_signal_handle_cancels_suspended_executor_and_allows_retry() {
        let (sent, received) = mpsc::sync_channel(1);
        let function = crate::NativeFunction::asynchronous(0, 0, move |context, _| {
            let pending = context.pending(Duration::from_secs(30), || Ok(()), || Ok(()))?;
            sent.send(context.cancellation()).unwrap();
            Ok(crate::HostOutcome::Pending(pending))
        })
        .unwrap();
        let config = EngineConfig {
            native_libraries: alloc::vec![
                crate::NativeLibrary::new(
                    "test signal",
                    alloc::vec![1],
                    alloc::collections::BTreeMap::from([("wait".into(), function)])
                )
                .unwrap()
            ],
            ..Default::default()
        };
        let executor = SchemeExecutor::new(config, 4, 1, 128).unwrap();
        let task = executor
            .submit("(import (rnrs) (test signal)) (wait)")
            .unwrap();
        let token = received.recv_timeout(WAIT).unwrap();
        let callback = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            let signal = token.signal_handle();
            thread::sleep(Duration::from_millis(30));
            signal.request();
        });
        let outcome = task.wait(WAIT);
        // Raw token cancellation retains the existing execution error mapping;
        // only Execution::cancel marks the task-level cancelled outcome.
        assert!(
            matches!(&outcome, Err(AwaitError::Failure(error)) if error.kind == ErrorKind::Cancelled),
            "{outcome:?}"
        );
        callback.join().unwrap();
        assert_eq!(
            executor.submit("42").unwrap().wait(WAIT).unwrap().values,
            ["42"]
        );
        executor.close();
        assert!(executor.await_termination(WAIT).unwrap());
    }

    #[test]
    fn admission_parameters_match_jvm_bounds() {
        for (capacity, parallelism, slice) in [
            (0, 1, 1),
            (257, 1, 1),
            (256, 0, 1),
            (256, 5, 1),
            (1, 2, 1),
            (1, 1, 0),
            (1, 1, 1_000_001),
        ] {
            assert!(
                matches!(SchemeExecutor::new(EngineConfig::default(), capacity, parallelism, slice),
                Err(error) if error.kind == ErrorKind::Range)
            );
        }
        let executor = SchemeExecutor::new(EngineConfig::default(), 256, 4, 1_000_000).unwrap();
        executor.close();
        assert!(executor.await_termination(WAIT).unwrap());
    }

    #[test]
    fn shutdown_only_cancels_outstanding_executions() {
        let executor = SchemeExecutor::new(EngineConfig::default(), 2, 1, 128).unwrap();
        let mut finished = Vec::new();
        for _ in 0..16 {
            let handle = executor.submit("42").unwrap();
            assert_eq!(handle.wait(WAIT).unwrap().values, ["42"]);
            finished.push(handle);
        }
        let failed = executor.submit("(car 1)").unwrap();
        assert!(matches!(failed.wait(WAIT), Err(AwaitError::Failure(_))));
        let (entered, ready) = mpsc::channel();
        let (resume, blocked) = mpsc::channel();
        let active = executor
            .submit_with(
                "42",
                10_000,
                alloc::vec!["active.ss".into()],
                Some(Box::new(move |_| {
                    entered.send(()).unwrap();
                    blocked.recv_timeout(WAIT).unwrap();
                    Ok(Box::new(|_| Ok(())))
                })),
            )
            .unwrap();
        ready.recv_timeout(WAIT).unwrap();
        let queued = executor.submit("7").unwrap();
        executor.close();
        resume.send(()).unwrap();
        assert!(executor.await_termination(WAIT).unwrap());
        assert!(active.is_cancellation_requested());
        assert!(queued.is_cancellation_requested());
        assert!(!failed.is_cancellation_requested());
        for handle in finished {
            assert!(!handle.is_cancellation_requested());
            assert!(!handle.cancel());
            assert_eq!(handle.wait(WAIT).unwrap().values, ["42"]);
        }
        assert!(lock(&executor.control.state).tasks.is_empty());
    }

    #[test]
    fn fatal_cleanup_does_not_mark_its_own_execution_cancelled() {
        let executor = SchemeExecutor::new(EngineConfig::default(), 1, 1, 128).unwrap();
        let failed = executor
            .submit_with(
                "42",
                10_000,
                alloc::vec!["fatal.ss".into()],
                Some(Box::new(|_| Ok(Box::new(|_| panic!("fatal cleanup"))))),
            )
            .unwrap();
        assert!(
            matches!(failed.wait(WAIT), Err(AwaitError::Failure(ref e)) if e.kind==ErrorKind::Fatal)
        );
        assert!(executor.await_termination(WAIT).unwrap());
        assert!(!failed.is_cancellation_requested());
        assert!(!failed.cancel());
        assert!(lock(&executor.control.state).tasks.is_empty());
    }

    struct Dropped(mpsc::Sender<thread::ThreadId>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            let _ = self.0.send(thread::current().id());
        }
    }

    #[test]
    fn queued_cancellation_retires_payload_on_owner_before_releasing_capacity() {
        let executor = SchemeExecutor::new(EngineConfig::default(), 2, 1, 128).unwrap();
        let (entered, owner) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let active = executor
            .submit_with(
                "42",
                10_000,
                alloc::vec!["active.ss".into()],
                Some(Box::new(move |_| {
                    entered.send(thread::current().id()).unwrap();
                    blocked.recv_timeout(WAIT).unwrap();
                    Ok(Box::new(|_| Ok(())))
                })),
            )
            .unwrap();
        let owner = owner.recv_timeout(WAIT).unwrap();
        let (dropped, drop_thread) = mpsc::channel();
        let captured = Dropped(dropped);
        let queued = executor
            .submit_with(
                "(",
                10_000,
                alloc::vec!["queued.ss".into()],
                Some(Box::new(move |_| {
                    drop(captured);
                    panic!("cancelled queued source must not compile or enroll")
                })),
            )
            .unwrap();
        assert!(queued.cancel());
        assert!(!queued.cancel());
        assert!(!queued.is_finished());
        assert!(matches!(
            queued.wait(Duration::ZERO),
            Err(AwaitError::Timeout)
        ));
        assert!(executor.submit("0").is_err());
        assert!(drop_thread.try_recv().is_err());
        release.send(()).unwrap();
        assert_eq!(active.wait(WAIT).unwrap().values, ["42"]);
        assert!(matches!(queued.wait(WAIT), Err(AwaitError::Cancelled)));
        assert_eq!(drop_thread.recv_timeout(WAIT).unwrap(), owner);
        assert!(lock(&queued.0.submission).is_none());
        assert!(lock(&active.0.submission).is_none());
        assert_eq!(
            executor.submit("7").unwrap().wait(WAIT).unwrap().values,
            ["7"]
        );
        executor.close();
        assert!(executor.await_termination(WAIT).unwrap());
    }
}
