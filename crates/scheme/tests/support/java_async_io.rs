use parrot_scheme_rust::{
    AsyncByteChannel, Cancellation, Channels, Clock, Engine, EngineConfig, ErrorKind, Fiber,
    FiberState, HostIoResult, IoCompletion, IoReply, OwnedChannels,
};
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};
const IMPORT: &str = "(import (rnrs)) ";
#[derive(Default)]
struct State {
    input: VecDeque<u8>,
    output: Vec<u8>,
    pending: VecDeque<IoCompletion>,
    closed: bool,
    block_read: bool,
    block_write: bool,
    zero_reads: usize,
    zero_writes: usize,
    read_failure: Option<Arc<io::Error>>,
    write_failure: Option<Arc<io::Error>>,
    close_failure: bool,
    fatal_close: bool,
    fatal_payload: Option<Arc<()>>,
    reads: usize,
    writes: usize,
    closes: usize,
    closing: Option<thread::ThreadId>,
}
#[derive(Default)]
struct Channel(Mutex<State>);
impl Channel {
    fn new(text: &str) -> Arc<Self> {
        let channel = Arc::new(Self::default());
        channel.0.lock().unwrap().input = text.as_bytes().iter().copied().collect();
        channel
    }
    fn edit(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.lock().unwrap());
    }
    fn pending(&self) -> IoCompletion {
        self.0
            .lock()
            .unwrap()
            .pending
            .pop_front()
            .expect("pending callback")
    }
    fn closes(&self) -> usize {
        self.0.lock().unwrap().closes
    }
    fn output(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().output.clone()).unwrap()
    }
}
fn offline() -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(io::Error::new(io::ErrorKind::NotConnected, "offline"))
}
impl AsyncByteChannel for Channel {
    fn is_open(&self) -> bool {
        !self.0.lock().unwrap().closed
    }
    fn read(&self, maximum: usize, completion: IoCompletion) {
        assert!(maximum > 0);
        let mut state = self.0.lock().unwrap();
        state.reads += 1;
        if state.block_read {
            state.pending.push_back(completion);
            return;
        }
        let result = if state.closed {
            Err(offline())
        } else if let Some(cause) = &state.read_failure {
            Err(Box::new(cause.clone()) as Box<dyn std::error::Error + Send + Sync>)
        } else if state.zero_reads > 0 {
            state.zero_reads -= 1;
            Ok(IoReply::Read(Some(vec![])))
        } else {
            Ok(IoReply::Read(state.input.pop_front().map(|b| vec![b])))
        };
        drop(state);
        completion(result);
    }
    fn write(&self, bytes: parrot_scheme_rust::IoBytes, completion: IoCompletion) {
        let mut state = self.0.lock().unwrap();
        state.writes += 1;
        if state.block_write {
            state.pending.push_back(completion);
            return;
        }
        let result = if state.closed {
            Err(offline())
        } else if let Some(cause) = &state.write_failure {
            Err(Box::new(cause.clone()) as Box<dyn std::error::Error + Send + Sync>)
        } else if state.zero_writes > 0 {
            state.zero_writes -= 1;
            Ok(IoReply::Written(0))
        } else {
            state.output.push(bytes[0]);
            Ok(IoReply::Written(1))
        };
        drop(state);
        completion(result);
    }
    fn close(&self) -> HostIoResult<()> {
        let mut state = self.0.lock().unwrap();
        state.closes += 1;
        state.closed = true;
        state.closing = Some(thread::current().id());
        let (fatal, failure) = (state.fatal_close, state.close_failure);
        let fatal_payload = state.fatal_payload.clone();
        let pending = core::mem::take(&mut state.pending);
        drop(state);
        for completion in pending {
            completion(Err(offline()));
        }
        if let Some(payload) = fatal_payload {
            std::panic::panic_any(payload);
        }
        assert!(!fatal, "fatal channel close");
        if failure { Err(offline()) } else { Ok(()) }
    }
}
fn owned(
    input: &Arc<Channel>,
    output: &Arc<Channel>,
    error: &Arc<Channel>,
    timeout: Duration,
) -> Arc<OwnedChannels> {
    let channels = Channels {
        input: input.clone(),
        output: output.clone(),
        error: error.clone(),
    };
    Arc::new(OwnedChannels::new(move || Ok(channels.clone()), timeout).unwrap())
}
fn engine(input: &Arc<Channel>, output: &Arc<Channel>, error: &Arc<Channel>) -> Engine {
    Engine::new(EngineConfig {
        host_io: Some(owned(input, output, error, Duration::from_secs(5))),
        ..Default::default()
    })
}
fn finish(fiber: &Fiber) -> parrot_scheme_rust::Result<parrot_scheme_rust::Evaluation> {
    for _ in 0..10000 {
        if fiber.run_slice(128)?.is_terminal() {
            return fiber.result();
        }
    }
    panic!("VM did not finish")
}
fn waiting(fiber: &Fiber) {
    for _ in 0..10000 {
        let state = fiber.run_slice(128).unwrap();
        if state == FiberState::Waiting {
            return;
        }
        assert!(!state.is_terminal(), "expected pending I/O");
    }
    panic!("VM never suspended")
}
fn worker(action: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let thread = thread::spawn(move || {
        action();
        let _ = sender.send(());
    });
    receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("callback worker did not finish");
    thread.join().unwrap();
}
#[test]
fn unicode_datums_and_separate_output_channels() {
    let input = Channel::new("😀\r\n(a 1)");
    let output = Channel::new("");
    let error = Channel::new("");
    let result=engine(&input,&output,&error).evaluate(&(IMPORT.to_owned()+"(display \"中文😀\") (display \"错\" (current-error-port)) (list (get-line (current-input-port)) (read) (eof-object? (read-char)))")).unwrap();
    assert_eq!(result.values, ["(\"😀\" (a 1) #t)"]);
    assert_eq!(output.output(), "中文😀");
    assert_eq!(error.output(), "错");
    for channel in [input, output, error] {
        assert_eq!(channel.closes(), 1);
    }
}
#[test]
fn zero_progress_retries_preserve_every_byte() {
    let input = Channel::new("😀");
    let output = Channel::new("");
    let error = Channel::new("");
    input.edit(|s| s.zero_reads = 4);
    output.edit(|s| s.zero_writes = 5);
    let result = engine(&input, &output, &error)
        .evaluate(&(IMPORT.to_owned() + "(display \"中\") (read-char)"))
        .unwrap();
    assert_eq!(result.values, ["#\\x1f600"]);
    assert_eq!(input.0.lock().unwrap().reads, 8);
    assert_eq!(output.0.lock().unwrap().writes, 8);
    assert_eq!(output.output(), "中");
}

#[test]
fn temporary_eof_on_async_input_can_resume_after_get() {
    let channel = Channel::new("");
    channel.edit(|state| state.block_read = true);
    let mut engine = engine(&channel, &channel, &channel);
    let fiber = engine.start(&(IMPORT.to_owned() + "(let* ((p (current-input-port)) (x (lookahead-char p))
        (y (get-char p)) (z (get-char p))) (list (eof-object? x) (eof-object? y) (char->integer z)))")).unwrap();
    waiting(&fiber);
    channel.pending()(Ok(IoReply::Read(None)));
    waiting(&fiber);
    channel.pending()(Ok(IoReply::Read(Some(vec![b'A']))));
    assert_eq!(finish(&fiber).unwrap().values, ["(#t #t 65)"]);
    assert_eq!(channel.0.lock().unwrap().reads, 2);
}
#[test]
fn endlessly_empty_channels_exhaust_instructions() {
    for read in [true, false] {
        let channel = Channel::new("");
        channel.edit(|s| {
            s.zero_reads = usize::MAX;
            s.zero_writes = usize::MAX;
        });
        let mut engine = engine(&channel, &channel, &channel);
        let fiber = engine
            .start_with(
                &(IMPORT.to_owned()
                    + if read {
                        "(read-char)"
                    } else {
                        "(display \"a\")"
                    }),
                3000,
                Cancellation::default(),
                vec!["budget".into()],
            )
            .unwrap();
        assert_eq!(finish(&fiber).unwrap_err().kind, ErrorKind::Resource);
        assert_eq!(channel.closes(), 1);
        let state = channel.0.lock().unwrap();
        assert!(if read { state.reads } else { state.writes } > 0);
    }
}
#[test]
fn pending_read_isolated_fibers_and_callback_owner() {
    let first = Channel::new("");
    first.edit(|s| s.block_read = true);
    let second = Channel::new("");
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let a = first.clone();
    let b = second.clone();
    let host = Arc::new(
        OwnedChannels::new(
            move || {
                Ok(Channels::shared(
                    if count.fetch_add(1, Ordering::SeqCst) == 0 {
                        a.clone()
                    } else {
                        b.clone()
                    },
                ))
            },
            Duration::from_secs(5),
        )
        .unwrap(),
    );
    let mut engine = Engine::new(EngineConfig {
        host_io: Some(host),
        ..Default::default()
    });
    let fiber = engine.start(&(IMPORT.to_owned() + "(read-char)")).unwrap();
    waiting(&fiber);
    let steps = fiber.statistics().instructions;
    for _ in 0..30 {
        assert_eq!(fiber.run_slice(1).unwrap(), FiberState::Waiting);
    }
    assert_eq!(fiber.statistics().instructions, steps);
    assert_eq!(first.0.lock().unwrap().reads, 1);
    assert_eq!(
        finish(&engine.start("(+ 40 2)").unwrap()).unwrap().values,
        ["42"]
    );
    let completion = first.pending();
    worker(move || completion(Ok(IoReply::Read(Some(vec![65])))));
    assert_eq!(fiber.state(), FiberState::Waiting);
    assert_eq!(fiber.statistics().instructions, steps);
    assert_eq!(first.closes(), 0);
    assert_eq!(finish(&fiber).unwrap().values, ["#\\x41"]);
    assert_eq!(
        first.0.lock().unwrap().closing,
        Some(thread::current().id())
    );
}
#[test]
fn cancellation_closes_aliases_once_and_rejects_late_completion() {
    for read in [true, false] {
        for failed in [false, true] {
            let channel = Channel::new("");
            channel.edit(|s| {
                s.block_read = read;
                s.block_write = !read;
            });
            let mut engine = engine(&channel, &channel, &channel);
            let fiber = engine
                .start(
                    &(IMPORT.to_owned()
                        + if read {
                            "(read-char)"
                        } else {
                            "(display \"x\")"
                        }),
                )
                .unwrap();
            waiting(&fiber);
            let token = fiber.pending_operation().unwrap();
            let completion = channel.pending();
            fiber.cancel();
            assert_eq!(finish(&fiber).unwrap_err().kind, ErrorKind::Cancelled);
            assert_eq!(channel.closes(), 1);
            assert_eq!(
                channel.0.lock().unwrap().closing,
                Some(thread::current().id())
            );
            worker(move || {
                completion(if failed {
                    Err(offline())
                } else {
                    Ok(if read {
                        IoReply::Read(Some(vec![65]))
                    } else {
                        IoReply::Written(1)
                    })
                })
            });
            assert_eq!(token.rejected_completions(), 1);
            assert_eq!(fiber.state(), FiberState::Cancelled);
            assert_eq!(channel.closes(), 1);
        }
    }
}
struct ManualClock(std::sync::atomic::AtomicU64);
impl Clock for ManualClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}
#[test]
fn timeout_retires_all_channels_before_scheme_handles_the_error() {
    use parrot_scheme_rust::{NativeFunction, NativeLibrary};

    for shared in [false, true] {
        let input = Channel::new("");
        input.edit(|s| s.block_read = true);
        let output = if shared {
            input.clone()
        } else {
            Channel::new("")
        };
        let error = if shared {
            input.clone()
        } else {
            Channel::new("")
        };
        let channels = [input.clone(), output.clone(), error.clone()];
        let owner = thread::current().id();
        let observe = NativeFunction::new(0, 0, move |ctx, _| {
            let all_closed = channels.iter().all(|channel| {
                let state = channel.0.lock().unwrap();
                state.closes == 1 && state.closing == Some(owner)
            });
            Ok(vec![ctx.integer(i64::from(all_closed))?])
        })
        .unwrap();
        let library =
            NativeLibrary::new("scope probe", vec![1], [("closed".into(), observe)].into())
                .unwrap();
        let clock = Arc::new(ManualClock(std::sync::atomic::AtomicU64::new(0)));
        let mut engine = Engine::new(EngineConfig {
            host_io: Some(owned(&input, &output, &error, Duration::from_nanos(10))),
            native_libraries: vec![library],
            clock: Some(clock.clone()),
            ..Default::default()
        });
        let fiber = engine.start("(import (rnrs) (scope probe)) (guard (c ((i/o-read-error? c) (closed))) (get-u8 (standard-input-port)))").unwrap();
        waiting(&fiber);
        let late = input.pending();
        clock.0.fetch_add(10, Ordering::SeqCst);
        assert_eq!(finish(&fiber).unwrap().values, ["1"]);
        late(Ok(IoReply::Read(Some(vec![65]))));
        fiber.close().unwrap();
        for channel in [input, output, error] {
            assert_eq!(channel.closes(), 1);
        }
    }
}

#[test]
fn deadlines_are_catchable_and_keep_requested_port() {
    for read in [true, false] {
        for textual in [true, false] {
            let channel = Channel::new("");
            channel.edit(|s| {
                s.block_read = read;
                s.block_write = !read;
            });
            let clock = Arc::new(ManualClock(std::sync::atomic::AtomicU64::new(100)));
            let mut engine = Engine::new(EngineConfig {
                host_io: Some(owned(
                    &channel,
                    &channel,
                    &channel,
                    Duration::from_nanos(10),
                )),
                clock: Some(clock.clone()),
                ..Default::default()
            });
            let direction = if read { "input" } else { "output" };
            let kind = if read { "read" } else { "write" };
            let prefix = if textual { "current" } else { "standard" };
            let operation = match (read, textual) {
                (true, true) => "(get-char p)",
                (true, false) => "(get-u8 p)",
                (false, true) => "(put-char p #\\a)",
                (false, false) => "(put-u8 p 65)",
            };
            let fiber=engine.start(&format!("{IMPORT}(define p ({prefix}-{direction}-port)) (guard (c ((i/o-{kind}-error? c) (eq? p (i/o-error-port c)))) {operation})")).unwrap();
            waiting(&fiber);
            clock.0.fetch_add(10, Ordering::SeqCst);
            assert_eq!(finish(&fiber).unwrap().values, ["#t"]);
            assert_eq!(channel.closes(), 1);
        }
    }
}
#[test]
fn callback_failures_keep_textual_binary_ports_and_original_cause() {
    for read in [true, false] {
        let cause = Arc::new(io::Error::new(io::ErrorKind::NotConnected, "offline"));
        let channel = Channel::new("");
        channel.edit(|s| {
            s.read_failure = Some(cause.clone());
            s.write_failure = Some(cause.clone());
        });
        let direction = if read { "input" } else { "output" };
        let kind = if read { "read" } else { "write" };
        let textual = if read {
            "(read-char)"
        } else {
            "(display \"x\")"
        };
        let binary = if read {
            "(get-u8 raw)"
        } else {
            "(put-u8 raw 1)"
        };
        let source = format!(
            "{IMPORT}(define raw (standard-{direction}-port)) (list (guard (c ((i/o-{kind}-error? c) (eq? (i/o-error-port c) (current-{direction}-port)))) {textual}) (guard (c ((i/o-{kind}-error? c) (eq? raw (i/o-error-port c)))) {binary}))"
        );
        assert_eq!(
            engine(&channel, &channel, &channel)
                .evaluate(&source)
                .unwrap()
                .values,
            ["(#t #t)"]
        );
        let next = Channel::new("");
        next.edit(|s| {
            s.read_failure = Some(cause.clone());
            s.write_failure = Some(cause.clone());
        });
        let error = engine(&next, &next, &next)
            .evaluate(&(IMPORT.to_owned() + textual))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Io);
        let retained = error
            .cause
            .as_ref()
            .unwrap()
            .downcast_ref::<Arc<io::Error>>()
            .unwrap();
        assert!(Arc::ptr_eq(retained, &cause));
        assert_eq!(retained.kind(), io::ErrorKind::NotConnected);
    }
}
#[test]
fn logical_close_transcode_and_lookahead_transfer() {
    let channel = Channel::new("AB");
    let source = IMPORT.to_owned()
        + "(define raw (standard-input-port)) (define ignored (lookahead-u8 raw)) (define p (transcoded-port raw (native-transcoder))) (close-port raw) (close-port (current-output-port)) (put-u8 (standard-output-port) 33) (flush-output-port (standard-output-port)) (list (get-char p) (get-char p) (eof-object? (get-char p)) (guard (c ((assertion-violation? c) #t)) (get-u8 raw)))";
    assert_eq!(
        engine(&channel, &channel, &channel)
            .evaluate(&source)
            .unwrap()
            .values,
        ["(#\\x41 #\\x42 #t #t)"]
    );
    assert_eq!(channel.output(), "!");
    assert_eq!(channel.closes(), 1);
}
#[test]
fn active_channel_reuse_preserves_first_session_and_reclaims_new_channels() {
    let input = Channel::new("");
    input.edit(|s| s.block_read = true);
    let first = Channel::new("");
    let second = Channel::new("");
    let input_copy = input.clone();
    let a = first.clone();
    let b = second.clone();
    let calls = AtomicUsize::new(0);
    let host = Arc::new(
        OwnedChannels::new(
            move || {
                let output: Arc<dyn AsyncByteChannel> = if calls.fetch_add(1, Ordering::SeqCst) == 0
                {
                    a.clone()
                } else {
                    b.clone()
                };
                Ok(Channels {
                    input: input_copy.clone(),
                    output: output.clone(),
                    error: output,
                })
            },
            Duration::from_secs(5),
        )
        .unwrap(),
    );
    let mut engine = Engine::new(EngineConfig {
        host_io: Some(host),
        ..Default::default()
    });
    let fiber = engine.start(&(IMPORT.to_owned() + "(read-char)")).unwrap();
    waiting(&fiber);
    assert_eq!(engine.start("42").err().unwrap().kind, ErrorKind::Io);
    assert_eq!(input.closes(), 0);
    assert_eq!(first.closes(), 0);
    assert_eq!(second.closes(), 1);
    fiber.cancel();
    assert_eq!(finish(&fiber).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(input.closes(), 1);
    assert_eq!(first.closes(), 1);
}
#[test]
fn closed_acquisition_and_cleanup_failures_attempt_every_channel() {
    let input = Channel::new("");
    let output = Channel::new("");
    let error = Channel::new("");
    input.edit(|s| s.closed = true);
    assert_eq!(
        engine(&input, &output, &error)
            .start("42")
            .err()
            .unwrap()
            .kind,
        ErrorKind::Io
    );
    for c in [input, output, error] {
        assert_eq!(c.closes(), 1);
    }
    let input = Channel::new("");
    let output = Channel::new("");
    let error = Channel::new("");
    input.edit(|s| s.close_failure = true);
    output.edit(|s| s.close_failure = true);
    let failure = engine(&input, &output, &error).evaluate("42").unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Io);
    assert_eq!(failure.suppressed.len(), 1);
    for c in [input, output, error] {
        assert_eq!(c.closes(), 1);
    }
}
#[test]
fn invalid_timeout_rejected_before_acquisition() {
    for duration in [
        Duration::ZERO,
        Duration::from_nanos(i64::MAX as u64),
        Duration::MAX,
    ] {
        assert!(
            OwnedChannels::new(
                || panic!("invalid configuration acquired channels"),
                duration
            )
            .is_err()
        );
    }
}
#[test]
fn runtime_acquisition_failure_closes_compiled_transformer_channels() {
    let expansion = Channel::new("");
    let copy = expansion.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let host = Arc::new(
        OwnedChannels::new(
            move || {
                if count.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(Channels::shared(copy.clone()))
                } else {
                    Err(offline())
                }
            },
            Duration::from_secs(5),
        )
        .unwrap(),
    );
    let mut engine = Engine::new(EngineConfig {
        host_io: Some(host),
        ..Default::default()
    });
    assert_eq!(
        engine
            .start("(import (for (rnrs) run expand)) (define-syntax m (lambda (s) #'42)) (m)")
            .err()
            .unwrap()
            .kind,
        ErrorKind::Io
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(expansion.closes(), 1);
    assert!(expansion.0.lock().unwrap().pending.is_empty());
}
#[test]
fn expansion_suspension_is_rejected_and_channels_are_retired() {
    let expansion = Channel::new("");
    expansion.edit(|s| s.block_write = true);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let channel = expansion.clone();
    let host = OwnedChannels::new(
        move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Channels::shared(channel.clone()))
        },
        Duration::from_secs(5),
    )
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        host_io: Some(Arc::new(host)),
        ..Default::default()
    });
    assert_eq!(engine.start("(import (for (rnrs) run expand)) (define-syntax m (lambda (s) (display \"x\") #'42)) (m)").err().unwrap().kind,ErrorKind::Unsupported);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(expansion.closes(), 1);
    assert!(expansion.0.lock().unwrap().pending.is_empty());
}
#[test]
fn fatal_cleanup_still_closes_every_channel() {
    let input = Channel::new("");
    let output = Channel::new("");
    let error = Channel::new("");
    let payload = Arc::new(());
    input.edit(|s| s.fatal_payload = Some(payload.clone()));
    let failure = engine(&input, &output, &error).evaluate("42").unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Fatal);
    failure
        .cause
        .as_ref()
        .unwrap()
        .downcast_ref::<parrot_scheme_rust::FatalPanic>()
        .unwrap()
        .with_payload::<Arc<()>, _>(|retained| {
            assert!(Arc::ptr_eq(retained.unwrap(), &payload));
        });
    for c in [input, output, error] {
        assert_eq!(c.closes(), 1);
    }
}

#[test]
fn multiple_close_failures_keep_first_fatal_and_remaining_driver_order() {
    let input = Channel::new("");
    let output = Channel::new("");
    let error = Channel::new("");
    let first = Arc::new(());
    let second = Arc::new(());
    input.edit(|s| s.close_failure = true);
    output.edit(|s| s.fatal_payload = Some(first.clone()));
    error.edit(|s| s.fatal_payload = Some(second.clone()));
    let failure = engine(&input, &output, &error).evaluate("42").unwrap_err();
    assert_eq!(failure.kind, ErrorKind::Fatal);
    assert_eq!(failure.suppressed.len(), 2);
    assert_eq!(failure.suppressed[0].kind, ErrorKind::Io);
    assert_eq!(failure.suppressed[1].kind, ErrorKind::Fatal);
    for (failure, expected) in [(&failure, &first), (&failure.suppressed[1], &second)] {
        failure
            .cause
            .as_ref()
            .unwrap()
            .downcast_ref::<parrot_scheme_rust::FatalPanic>()
            .unwrap()
            .with_payload::<Arc<()>, _>(|value| {
                assert!(Arc::ptr_eq(value.unwrap(), expected));
            });
    }
    for c in [input, output, error] {
        assert_eq!(c.closes(), 1);
    }
}

#[test]
fn separate_factories_cannot_share_an_active_channel() {
    let shared = Channel::new("");
    let mut first = engine(&shared, &shared, &shared);
    let first_fiber = first.start("42").unwrap();
    let fresh_output = Channel::new("");
    let fresh_error = Channel::new("");
    let mut other = engine(&shared, &fresh_output, &fresh_error);
    assert_eq!(other.start("99").err().unwrap().kind, ErrorKind::Io);
    assert_eq!(shared.closes(), 0);
    assert_eq!(fresh_output.closes(), 1);
    assert_eq!(fresh_error.closes(), 1);
    assert_eq!(finish(&first_fiber).unwrap().values, ["42"]);
    assert_eq!(shared.closes(), 1);
}

#[test]
fn fatal_channel_cleanup_takes_precedence_over_a_scheme_failure() {
    let input = Channel::new("");
    let output = Channel::new("");
    let errors = Channel::new("");
    input.edit(|s| s.fatal_close = true);
    let error = engine(&input, &output, &errors)
        .evaluate("(/ 1 0)")
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Fatal);
    assert!(
        error
            .suppressed
            .iter()
            .any(|e| e.kind == ErrorKind::Numeric),
        "{error:?}"
    );
    assert!(error.cause.is_some());
    for c in [input, output, errors] {
        assert_eq!(c.closes(), 1);
    }
}

#[test]
fn expansion_cleanup_failures_are_reported_after_success_and_compile_failure() {
    for source in [
        "(import (for (rnrs) run expand)) (define-syntax m (lambda (s) #'42)) (m)",
        "(import (for (rnrs) run expand)) (define-syntax m (lambda (s) (syntax-violation 'm \"broken\" s))) (m)",
    ] {
        let expansion = Channel::new("");
        expansion.edit(|s| s.fatal_close = true);
        let runtime = Channel::new("");
        let (first, next) = (expansion.clone(), runtime.clone());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let host = OwnedChannels::new(
            move || {
                Ok(Channels::shared(
                    if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                        first.clone()
                    } else {
                        next.clone()
                    },
                ))
            },
            Duration::from_secs(5),
        )
        .unwrap();
        let mut owner = Engine::new(EngineConfig {
            host_io: Some(Arc::new(host)),
            ..Default::default()
        });
        let error = owner.evaluate(source).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Fatal, "{error:?}");
        assert_eq!(expansion.closes(), 1);
        if calls.load(Ordering::SeqCst) > 1 {
            assert_eq!(runtime.closes(), 1);
        }
    }
}

fn executor_fixture(
    timeout: Duration,
) -> (
    parrot_scheme_rust::SchemeExecutor,
    std::sync::mpsc::Receiver<Arc<Channel>>,
) {
    let (sender, sessions) = std::sync::mpsc::channel();
    let host = OwnedChannels::new(
        move || {
            let channel = Channel::new("");
            channel.edit(|s| s.block_read = true);
            sender.send(channel.clone()).unwrap();
            Ok(Channels::shared(channel))
        },
        timeout,
    )
    .unwrap();
    let executor = parrot_scheme_rust::SchemeExecutor::new(
        EngineConfig {
            host_io: Some(Arc::new(host)),
            ..Default::default()
        },
        4,
        2,
        128,
    )
    .unwrap();
    (executor, sessions)
}
fn await_callback(channel: &Channel) -> IoCompletion {
    let started = std::time::Instant::now();
    loop {
        if let Some(callback) = channel.0.lock().unwrap().pending.pop_front() {
            return callback;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "no callback registered"
        );
        thread::yield_now();
    }
}
#[test]
fn dedicated_executor_deadline_and_shutdown_retire_on_owner() {
    let (executor, sessions) = executor_fixture(Duration::from_millis(100));
    let timed = executor
        .submit(&(IMPORT.to_owned() + "(guard (c ((i/o-read-error? c) 'expired)) (read-char))"))
        .unwrap();
    let a = sessions.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        timed.wait(Duration::from_secs(5)).unwrap().values,
        ["expired"]
    );
    assert_eq!(a.closes(), 1);
    let blocked = executor
        .submit(&(IMPORT.to_owned() + "(read-char)"))
        .unwrap();
    let b = sessions.recv_timeout(Duration::from_secs(5)).unwrap();
    let _callback = await_callback(&b);
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
    assert!(matches!(
        blocked.wait(Duration::from_secs(5)),
        Err(parrot_scheme_rust::AwaitError::Failure(_))
    ));
    assert_eq!(b.closes(), 1);
    assert_ne!(b.0.lock().unwrap().closing, Some(thread::current().id()));
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
    assert!(executor.termination_failure().is_none());
}
#[test]
fn dedicated_executor_wakes_for_completion_and_cancellation() {
    let (executor, sessions) = executor_fixture(Duration::from_secs(5));
    let first = executor
        .submit(&(IMPORT.to_owned() + "(read-char)"))
        .unwrap();
    let a = sessions.recv_timeout(Duration::from_secs(5)).unwrap();
    let completion = await_callback(&a);
    let other = executor.submit("42").unwrap();
    assert_eq!(other.wait(Duration::from_secs(5)).unwrap().values, ["42"]);
    completion(Ok(IoReply::Read(Some(vec![65]))));
    assert_eq!(
        first.wait(Duration::from_secs(5)).unwrap().values,
        ["#\\x41"]
    );
    assert_eq!(a.closes(), 1);
    while sessions.try_recv().is_ok() {}
    let cancelled = executor
        .submit(&(IMPORT.to_owned() + "(read-char)"))
        .unwrap();
    let b = sessions.recv_timeout(Duration::from_secs(5)).unwrap();
    let _callback = await_callback(&b);
    assert!(cancelled.cancel());
    match cancelled.wait(Duration::from_secs(5)).unwrap_err() {
        parrot_scheme_rust::AwaitError::Failure(error) => {
            assert_eq!(error.kind, ErrorKind::Cancelled)
        }
        error => panic!("{error}"),
    }
    assert_eq!(b.closes(), 1);
    executor.close();
    assert!(executor.await_termination(Duration::from_secs(5)).unwrap());
    assert!(executor.termination_failure().is_none());
}
struct SocketChannel {
    stream: std::net::TcpStream,
    closed: std::sync::atomic::AtomicBool,
}
impl AsyncByteChannel for SocketChannel {
    fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }
    fn read(&self, maximum: usize, completion: IoCompletion) {
        use std::io::Read;
        let stream = self.stream.try_clone();
        thread::spawn(move || {
            completion(
                stream
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
                    .and_then(|mut stream| {
                        let mut bytes = vec![0; maximum];
                        let count = stream.read(&mut bytes)?;
                        bytes.truncate(count);
                        Ok(IoReply::Read(if count == 0 { None } else { Some(bytes) }))
                    }),
            );
        });
    }
    fn write(&self, bytes: parrot_scheme_rust::IoBytes, completion: IoCompletion) {
        use std::io::Write;
        let stream = self.stream.try_clone();
        thread::spawn(move || {
            completion(
                stream
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
                    .and_then(|mut stream| Ok(IoReply::Written(stream.write(&bytes)?))),
            );
        });
    }
    fn close(&self) -> HostIoResult<()> {
        self.closed.store(true, Ordering::SeqCst);
        self.stream.shutdown(std::net::Shutdown::Both)?;
        Ok(())
    }
}
#[test]
fn localhost_socket_transfers_real_utf8_and_owned_eof() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all("😀\r\n(a 1)".as_bytes()).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut output = String::new();
        stream.read_to_string(&mut output).unwrap();
        output
    });
    let stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let channel = Arc::new(SocketChannel {
        stream,
        closed: std::sync::atomic::AtomicBool::new(false),
    });
    let copy = channel.clone();
    let host = OwnedChannels::new(
        move || Ok(Channels::shared(copy.clone())),
        Duration::from_secs(5),
    )
    .unwrap();
    let mut engine = Engine::new(EngineConfig {
        host_io: Some(Arc::new(host)),
        ..Default::default()
    });
    assert_eq!(engine.evaluate(&(IMPORT.to_owned()+"(define line (get-line (current-input-port))) (display \"回😀\") (list line (read) (eof-object? (read-char)))")).unwrap().values,["(\"😀\" (a 1) #t)"]);
    assert!(!channel.is_open());
    assert_eq!(server.join().unwrap(), "回😀");
}

#[test]
fn pending_stream_failure_transfers_owned_diagnostics_and_retires_the_operation() {
    use parrot_scheme_rust::{Error, ErrorCause};
    for read in [true, false] {
        for driver_cause in [true, false] {
            let host = OwnedChannels::new(
                || {
                    let channel = Channel::new("");
                    channel.edit(|state| {
                        state.block_read = true;
                        state.block_write = true;
                    });
                    Ok(Channels::shared(channel))
                },
                Duration::from_secs(5),
            )
            .unwrap();
            let mut engine = Engine::new(EngineConfig {
                host_io: Some(Arc::new(host)),
                ..Default::default()
            });
            let operation = if read {
                "(get-u8 (standard-input-port))"
            } else {
                "(put-u8 (standard-output-port) 65)"
            };
            let fiber = engine.start(&(IMPORT.to_owned() + operation)).unwrap();
            waiting(&fiber);
            let token = fiber.pending_operation().unwrap();
            let mut original = Error::new(ErrorKind::Io, "失".repeat(8192));
            let buffer = original.message.as_ptr();
            let driver = driver_cause
                .then(|| ErrorCause::from_shared(Arc::new(io::Error::other("driver"))).unwrap());
            original.cause = driver.clone();
            assert!(token.fail(original));
            let failure = finish(&fiber).unwrap_err();
            assert_eq!(failure.kind, ErrorKind::Io);
            let cause = failure.cause.as_ref().unwrap();
            if let Some(driver) = driver {
                assert!(ErrorCause::ptr_eq(cause, &driver));
            } else {
                let inner = cause.downcast_ref::<Error>().unwrap();
                assert_eq!(inner.message.as_ptr(), buffer);
                assert_eq!(inner.message.chars().count(), 8192);
            }
            assert!(token.is_retired());
            assert_eq!(
                engine.evaluate(&(IMPORT.to_owned() + "42")).unwrap().values,
                ["42"]
            );
        }
    }
}
