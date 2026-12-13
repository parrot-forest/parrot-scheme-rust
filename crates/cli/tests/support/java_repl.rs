use super::*;
use std::{
    io::Write,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
struct LiveProcess {
    directory: Directory,
    child: Child,
}
impl LiveProcess {
    fn new(prompts: bool) -> Self {
        let directory = Directory::new();
        let child = Command::new(env!("CARGO_BIN_EXE_parrot-scheme-rust"))
            .arg(if prompts { "--repl" } else { "--no-prompt" })
            .current_dir(&directory.0)
            .stdin(Stdio::piped())
            .stdout(fs::File::create(directory.0.join("stdout.txt")).unwrap())
            .stderr(fs::File::create(directory.0.join("stderr.txt")).unwrap())
            .spawn()
            .unwrap();
        Self { directory, child }
    }
    fn write(&mut self, text: &str) {
        let input = self.child.stdin.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.flush().unwrap();
    }
    fn output(&self) -> String {
        fs::read_to_string(self.directory.0.join("stdout.txt")).unwrap()
    }
    fn errors(&self) -> String {
        fs::read_to_string(self.directory.0.join("stderr.txt")).unwrap()
    }
    #[cfg(unix)]
    fn wait_for(&mut self, text: &str, error: bool) {
        let started = Instant::now();
        loop {
            let observed = if error { self.errors() } else { self.output() };
            if observed.contains(text) {
                return;
            }
            assert!(self.child.try_wait().unwrap().is_none(), "{observed}");
            assert!(started.elapsed() < Duration::from_secs(10), "{observed}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn wait(&mut self, seconds: u64) -> i32 {
        self.child.stdin.take();
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code().unwrap_or(-1);
            }
            assert!(
                started.elapsed() < Duration::from_secs(seconds),
                "REPL timeout: {}",
                self.errors()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Drop for LiveProcess {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            self.child.kill().unwrap();
            self.child.wait().unwrap();
        }
    }
}
fn execute(source: &str) -> (i32, String, String) {
    let streams = Arc::new(Streams {
        input: Mutex::new(Cursor::new(source.as_bytes().to_vec())),
        ..Default::default()
    });
    let status = streams.run(&["--no-prompt"]);
    (status, streams.output(), streams.errors())
}
#[test]
fn malformed_hex_escape_does_not_swallow_the_following_command() {
    let (status, out, err) = execute("\"\\xG\n(+ 40 2)\n:quit\n");
    assert_eq!(status, 1);
    assert!(err.contains("Invalid Unicode escape"), "{err}");
    assert_eq!(out, "42\n");
}
#[test]
fn multiline_unicode_multiple_values_and_read_share_input() {
    let (status, out, err) =
        execute("(define (sum x)\n (+ x 2))\n(sum 40)\n(values 1 2)\n(read)\n你好\n(sum 3)\n");
    assert_eq!(status, 0, "{err}");
    assert_eq!(out, "42\n1\n2\n你好\n5\n");
    assert_eq!(err, "");
}
#[test]
fn colon_in_multiline_string_and_abort() {
    let (status, out, err) = execute("\"abc\n:literal\"\n(\n:abort\n(+ 1 2)\n");
    assert_eq!(status, 0, "{err}");
    assert_eq!(out, "\"abc\\n:literal\"\n3\n");
    assert_eq!(err, "");
}

#[test]
fn repl_commands_consume_exactly_one_colon() {
    let (status, out, err) = execute("::quit\n42\n");
    assert_eq!(status, 1);
    assert_eq!(out, "42\n");
    assert!(err.contains("未知命令"), "{err}");
}

#[test]
fn repl_commands_use_java_whitespace_boundaries() {
    for whitespace in [
        ' ', '\t', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', '\u{1680}', '\u{2000}', '\u{2006}',
        '\u{2008}', '\u{205f}', '\u{3000}',
    ] {
        let input = format!("{whitespace}:budget{whitespace}2000{whitespace}\n:budget\n");
        let (status, out, err) = execute(&input);
        assert_eq!(status, 0, "U+{:04X}: {err}", u32::from(whitespace));
        assert_eq!(out, "instruction-budget=2000\ninstruction-budget=2000\n");
        assert_eq!(err, "");
    }
    for excluded in ['\u{a0}', '\u{2007}', '\u{202f}'] {
        let (status, out, err) = execute(&format!("{excluded}:quit\n42\n"));
        assert_eq!(status, 1, "U+{:04X}", u32::from(excluded));
        assert_eq!(out, "42\n");
        assert!(!err.is_empty());
    }
}

#[test]
fn repl_trace_prints_automatically_and_clear_does_not_replay_history() {
    let (status, out, err) =
        execute(":trace instructions\n(+ 20 22)\n:trace off\n:trace clear\n:trace show\n");
    assert_eq!(status, 0, "{err}");
    assert!(out.starts_with("trace "), "{out}");
    assert!(out.ends_with("42\n"), "{out}");
    assert_eq!(err, "");
    let (status, out, err) =
        execute(":trace instructions\n42\n:reset\n:trace instructions\n43\n:trace off\n");
    assert_eq!(status, 0, "{err}");
    assert!(
        out.split("会话已重置\n")
            .nth(1)
            .unwrap()
            .starts_with("trace "),
        "{out}"
    );
    assert!(out.ends_with("43\n"), "{out}");
}

#[test]
fn repl_trace_covers_successive_submissions_and_history_rollover() {
    let (status, out, err) = execute(
        ":trace instructions\n(let loop ((n 200)) (if (= n 0) 41 (loop (- n 1))))\n42\n:trace clear\n43\n:trace off\n",
    );
    assert_eq!(status, 0, "{err}");
    let (_, second) = out.split_once("41\n").unwrap();
    assert!(second.starts_with("trace "), "{second}");
    let (_, third) = second.split_once("42\n").unwrap();
    assert!(third.starts_with("trace "), "{third}");
    assert!(third.ends_with("43\n"), "{third}");
    let counts: Vec<u64> = out
        .lines()
        .filter_map(|line| line.strip_prefix("trace "))
        .map(|line| line.split_whitespace().next().unwrap().parse().unwrap())
        .collect();
    assert!(counts.len() > 1024);
    assert!(counts.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(err, "");
}

#[test]
fn repl_empty_failure_and_stack_have_explicit_results() {
    let (status, out, err) = execute(":error\n:bt\n42\n");
    assert_eq!(status, 0, "{err}");
    assert_eq!(out, "没有未捕获错误\n调用栈为空\n42\n");
    assert_eq!(err, "");
}

#[test]
fn repl_breakpoint_listing_uses_public_locations() {
    let (status, out, err) = execute(":break f\n:break sample.ss:12\n:breakpoints\n:quit\n");
    assert_eq!(status, 0, "{err}");
    assert_eq!(out, "断点 1\n断点 2\n1 f\n2 sample.ss:12\n");
    assert_eq!(err, "");
}
#[test]
fn errors_recover_and_batch_status_indicates_failure() {
    let (status, out, err) = execute("(define x 9)\n(car 1)\n:error\nx\n(]\n(+ x 1)\n");
    assert_eq!(status, 1);
    assert!(err.contains("Expected pair"), "{err}");
    assert!(err.contains("Mismatched"), "{err}");
    assert!(out.ends_with("9\n10\n"), "{out}");
    assert!(out.contains("#0"), "{out}");
}
#[test]
fn debugger_inspects_locals_and_recovers_bad_frame() {
    let (status, out, err) = execute(
        "(define (f x) (+ x 1))\n:break f\n(f 41)\n:istep\n:frame 99\n:locals\n:print x\n:inspect x\n:bt\n:source\n:bytecode f\n:state\n:continue\n",
    );
    assert_eq!(status, 1);
    assert!(out.contains("x = 41"), "{out}");
    assert!(out.contains("value: #1 Int 41"), "{out}");
    assert!(out.contains("paused=true"), "{out}");
    assert!(out.ends_with("42\n"), "{out}");
    assert!(err.contains("没有对应调用帧"), "{err}");
}
#[test]
fn reset_discards_definitions_and_exit_preserves_status() {
    let (status, out, err) = execute("(define x 1)\n:reset\nx\n(exit 7)\n(display \"never\")\n");
    assert_eq!(status, 7, "{err}");
    assert!(err.contains("Unbound"), "{err}");
    assert!(!out.contains("never"));
}
#[test]
fn incomplete_eof_and_explicit_cancel_recover() {
    let (status, out, err) = execute(":debug (let loop () (loop))\n:cancel\n(+ 2 3)\n(\n");
    assert_eq!(status, 1);
    assert!(err.contains("cancelled"), "{err}");
    assert!(err.contains("尚未闭合"), "{err}");
    assert!(out.ends_with("5\n"), "{out}");
}
#[test]
fn packaged_repl_keeps_state_recovers_and_shares_scheme_input() {
    let mut process = LiveProcess::new(false);
    process.write("(define x 40)\n(+ x 2)\n(read)\n你好\n(car 1)\n:error\nx\n");
    assert_eq!(process.wait(20), 1);
    let out = process.output();
    assert!(out.starts_with("42\n你好\n"), "{out}");
    assert!(out.contains("#0"));
    assert!(out.ends_with("40\n"), "{out}");
    assert!(process.errors().contains("Expected pair"));
}
#[test]
fn packaged_repl_debugger_runs_actual_closure() {
    let mut process = LiveProcess::new(false);
    process.write("(define (f x) (+ x 1))\n:break f\n(f 41)\n:args\n:istep\n:locals\n:bt\n:bytecode f\n:state\n:continue\n");
    assert_eq!(process.wait(20), 0, "{}", process.errors());
    let out = process.output();
    assert!(out.contains("暂停: breakpoint"));
    assert!(out.contains("0 = 41"));
    assert!(out.contains("x = 41"));
    assert!(out.contains("parameters=[x]"));
    assert!(out.contains("paused=true"));
    assert!(out.ends_with("42\n"));
    assert_eq!(process.errors(), "");
}
#[cfg(unix)]
#[test]
fn sigint_before_first_submission_and_after_reset_preserves_repl_and_cancels_expansion() {
    for reset in [false, true] {
        for expansion in [false, true] {
            let mut process = LiveProcess::new(true);
            process.wait_for("scheme> ", false);
            if reset {
                process.write("41\n:reset\n");
                process.wait_for("会话已重置\n", false);
            }
            if expansion {
                process.write(":budget 1000000000\n(import (rnrs)) (define-syntax stall (lambda (stx) (display \"EXPANDING\") (newline) (flush-output-port (current-output-port)) (let loop () (loop)))) (stall)\n");
                process.wait_for("EXPANDING\n", false);
            }
            let status = Command::new("/bin/kill")
                .args(["-INT", &process.child.id().to_string()])
                .status()
                .unwrap();
            assert!(status.success());
            if expansion {
                process.wait_for("[cancelled]", true);
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
            process.write("(+ 20 22)\n:quit\n");
            assert_eq!(process.wait(10), 0, "{}", process.errors());
            assert!(process.output().contains("42\n"), "{}", process.output());
            if !expansion {
                assert_eq!(process.errors(), "");
            }
        }
    }
}
#[cfg(unix)]
#[test]
fn sigint_cancels_code_and_same_process_accepts_next_expression() {
    let mut process = LiveProcess::new(true);
    process.write(":budget 1000000000\n(define count 0)\n(let loop () (set! count (+ count 1)) (if (= count 1) (begin (display \"RUNNING\") (newline)) #f) (loop))\n");
    let started = Instant::now();
    while !process.output().contains("RUNNING")
        && process.child.try_wait().unwrap().is_none()
        && started.elapsed() < Duration::from_secs(10)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(process.output().contains("RUNNING"), "{}", process.errors());
    let mut signal = Command::new("/bin/kill")
        .args(["-INT", &process.child.id().to_string()])
        .spawn()
        .unwrap();
    let deadline = Instant::now();
    let status = loop {
        if let Some(status) = signal.try_wait().unwrap() {
            break status;
        }
        if deadline.elapsed() > Duration::from_secs(5) {
            signal.kill().unwrap();
            signal.wait().unwrap();
            panic!("signal command timed out");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(status.code(), Some(0));
    process.write("(+ 20 22)\n(> count 0)\n:quit\n");
    assert_eq!(process.wait(15), 0, "{}", process.errors());
    assert!(
        process.errors().contains("[cancelled]"),
        "{}",
        process.errors()
    );
    assert!(process.output().contains("42\n"), "{}", process.output());
    assert!(process.output().contains("#t\n"), "{}", process.output());
}

#[cfg(unix)]
#[test]
fn sigint_after_reset_cancels_new_session_and_repeats_without_stale_handler() {
    let mut process = LiveProcess::new(true);
    process.wait_for("scheme> ", false);
    for round in 0..3 {
        process.write(&format!(":reset\n:budget 1000000000\n(let loop ((first #t)) (if first (begin (display \"READY-{round}\") (newline) (flush-output-port (current-output-port))) #f) (loop #f))\n"));
        process.wait_for(&format!("READY-{round}\n"), false);
        assert!(
            Command::new("/bin/kill")
                .args(["-INT", &process.child.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        process.write(&format!("(display \"RECOVERED-{round}\") (newline)\n"));
        process.wait_for(&format!("RECOVERED-{round}\n"), false);
    }
    process.write("(+ 20 22)\n:quit\n");
    assert_eq!(process.wait(10), 0, "{}", process.errors());
    assert_eq!(process.errors().matches("[cancelled]").count(), 3);
    assert!(process.output().contains("42\n"));
}
