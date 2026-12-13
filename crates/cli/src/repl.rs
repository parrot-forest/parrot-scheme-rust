use super::*;
use parrot_scheme_rust::{
    DebugMode, DebugSnapshot, DebugTrace, Engine, EngineConfig, FiberState, Interaction,
};
use std::collections::VecDeque;
fn command_whitespace(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | '\u{1c}'..='\u{20}' | '\u{1680}'
        | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}
fn stream_error(cause: Box<dyn std::error::Error + Send + Sync>) -> Error {
    let mut error = Error::new(ErrorKind::Io, "Standard stream operation failed");
    error.set_boxed_cause(cause);
    error
}

struct Repl {
    engine: Engine,
    session: Interaction,
    host: Arc<dyn HostIo>,
    prompts: bool,
    buffered: String,
    ordinal: u64,
    selected_frame: usize,
    budget: u64,
    failures: usize,
    last_trace: Option<u64>,
    exit_status: Option<i32>,
    quit: bool,
    history: VecDeque<String>,
    #[cfg(unix)]
    interrupt: Option<signal_hook::SigId>,
}
pub(super) fn run(
    sources: BTreeMap<String, String>,
    host: Arc<dyn HostIo>,
    prompts: bool,
    limits: Limits,
) -> Result<i32> {
    let mut engine = Engine::new(EngineConfig {
        limits: limits.clone(),
        named_library_sources: sources.into_iter().collect(),
        host_io: Some(host.clone()),
        ..Default::default()
    });
    let session = engine.interaction()?;
    let mut repl = Repl {
        engine,
        session,
        host,
        prompts,
        buffered: String::new(),
        ordinal: 0,
        selected_frame: 0,
        budget: limits.instructions,
        failures: 0,
        last_trace: None,
        exit_status: None,
        quit: false,
        history: VecDeque::new(),
        #[cfg(unix)]
        interrupt: None,
    };
    #[cfg(unix)]
    repl.bind_interrupt()?;
    repl.run()
}
impl Repl {
    #[cfg(unix)]
    fn bind_interrupt(&mut self) -> Result<()> {
        let signal = self.session.cancellation()?.signal_handle();
        // SAFETY: the handler borrows an already-created handle and only performs
        // an atomic bit write. It never allocates, takes a lock, or invokes Scheme.
        // signal-hook owns the closure until unregistration is safe. Its platform
        // registration allocations remain outside the VM's fallible allocator API.
        let next = unsafe {
            signal_hook::low_level::register(signal_hook::consts::SIGINT, move || signal.request())
        }
        .map_err(Error::host)?;
        if let Some(old) = self.interrupt.replace(next) {
            signal_hook::low_level::unregister(old);
        }
        Ok(())
    }
    fn output(&self, text: &str) -> Result<()> {
        self.host
            .write(HostStream::Output, text.as_bytes())
            .map_err(stream_error)?;
        self.host.flush(HostStream::Output).map_err(stream_error)
    }
    fn report(&mut self, error: Error) -> Result<()> {
        self.failures += 1;
        self.host
            .write(
                HostStream::Error,
                diagnostics::render(&error, true).as_bytes(),
            )
            .map_err(stream_error)?;
        self.host.flush(HostStream::Error).map_err(stream_error)
    }
    fn run(&mut self) -> Result<i32> {
        if self.prompts {
            self.output("parrot-scheme-rust REPL  (:help)\n")?;
        }
        while !self.quit {
            if self.prompts {
                self.output(if !self.buffered.is_empty() {
                    "...> "
                } else if self.session.paused()? {
                    "debug> "
                } else {
                    "scheme> "
                })?;
            }
            let Some(line) = self.session.read_line()? else {
                if !self.buffered.is_empty() {
                    self.report(Error::new(ErrorKind::Reader, "输入结束，但表达式尚未闭合"))?;
                }
                break;
            };
            let text = line.trim_start_matches(command_whitespace);
            let result = if line.trim_matches(command_whitespace) == ":abort"
                || self.buffered.is_empty() && text.starts_with(':')
            {
                self.command(&text[1..])
            } else {
                self.expression(&line)
            };
            if let Err(error) = result {
                self.report(error)?;
            }
        }
        self.session.close()?;
        Ok(self
            .exit_status
            .unwrap_or(if self.prompts || self.failures == 0 {
                0
            } else {
                1
            }))
    }
    fn expression(&mut self, line: &str) -> Result<()> {
        if !self.session.is_terminal()? {
            return Err(Error::new(ErrorKind::State, "当前表达式已暂停"));
        }
        if self.buffered.is_empty() {
            self.ordinal += 1;
        }
        self.buffered.push_str(line);
        self.buffered.push('\n');
        if self.buffered.len() > MAX_SOURCE {
            self.buffered.clear();
            return Err(Error::new(ErrorKind::Resource, "表达式超过1MiB上限"));
        }
        let name = format!("<repl-{}>", self.ordinal);
        match self.session.inspect_input(&name, &self.buffered) {
            Ok(parrot_scheme_rust::InputStatus::Incomplete) => return Ok(()),
            Err(error) => {
                self.buffered.clear();
                return Err(error);
            }
            Ok(parrot_scheme_rust::InputStatus::Empty) => {
                self.buffered.clear();
                return Ok(());
            }
            Ok(_) => {}
        }
        let source = std::mem::take(&mut self.buffered);
        self.evaluate(name, source, false)
    }
    fn evaluate(&mut self, name: String, source: String, debug: bool) -> Result<()> {
        if !self.session.is_terminal()? {
            return Err(Error::new(ErrorKind::State, "先完成或取消当前表达式"));
        }
        if self.history.len() == 256 {
            self.history.pop_front();
        }
        self.history.push_back(format!(
            "{name} {}",
            source.trim_matches(command_whitespace)
        ));
        self.selected_frame = 0;
        self.session.start(&name, &source)?;
        if debug {
            self.session.with_debugger(|d| d.pause())?;
        }
        self.pump()
    }
    fn pump(&mut self) -> Result<()> {
        while !self.session.is_terminal()? && !self.session.paused()? {
            if self.session.pump(4096)? == FiberState::Waiting {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        self.trace_output()?;
        if self.session.paused()? {
            self.output(&format!(
                "暂停: {} {}\n",
                self.session.with_debugger(|d| d.reason().to_string())?,
                self.session.event()?
            ))?;
        } else {
            let result = self.session.result()?;
            if let Some(status) = result.exit_status {
                self.exit_status = Some(status);
                self.quit = true;
            }
            for value in result.printed_values() {
                let value = value?;
                self.output(&format!("{value}\n"))?;
            }
        }
        Ok(())
    }
    fn resume(&mut self, mode: DebugMode) -> Result<()> {
        if self.session.is_terminal()? {
            return Err(Error::new(ErrorKind::State, "没有暂停的表达式"));
        }
        self.selected_frame = 0;
        self.session.resume(mode)?;
        self.pump()
    }
    fn backtrace(&self, snapshot: &DebugSnapshot) -> Result<()> {
        for frame in &snapshot.frames {
            self.output(&format!(
                "#{} {} {} pc={}\n",
                frame.index, frame.procedure, frame.source, frame.pc
            ))?;
        }
        if snapshot.frames.is_empty() {
            self.output("调用栈为空\n")?;
        }
        Ok(())
    }
    fn trace_output(&mut self) -> Result<()> {
        for event in self
            .session
            .with_debugger(|debugger| debugger.history().clone())?
        {
            if self
                .last_trace
                .is_none_or(|previous| event.instructions > previous)
            {
                self.output(&format!("trace {event}\n"))?;
                self.last_trace = Some(event.instructions);
            }
        }
        Ok(())
    }
    fn command(&mut self, text: &str) -> Result<()> {
        let (command, argument) = text.split_once(command_whitespace).unwrap_or((text, ""));
        let argument = argument.trim_matches(command_whitespace);
        let invalid = |message: &str| Error::new(ErrorKind::Range, message);
        match command {
            "q"|"quit" => self.quit=true,
            "help" => self.output(":load :debug :continue :step :next :finish :istep :cancel :break :delete :bt :frame :locals :print :inspect :args :globals :macros :state :bytecode :source :error :trace :history :budget :reset :quit\n")?,
            "abort" => self.buffered.clear(),
            "reset" => {
                self.session.close()?; self.session=self.engine.interaction()?; self.session.budget(self.budget)?;
                #[cfg(unix)]
                self.bind_interrupt()?;
                self.selected_frame=0; self.buffered.clear(); self.last_trace=None; self.output("会话已重置\n")?;
            },
            "load" => { let path=Path::new(argument).canonicalize().map_err(Error::host)?; self.evaluate(path.to_string_lossy().into(),read_source(&path)?,false)?; },
            "debug" => { if argument.is_empty() { return Err(invalid("缺少 Scheme 表达式")); } self.ordinal+=1; self.evaluate(format!("<repl-{}>",self.ordinal),argument.into(),true)?; },
            "c"|"continue" => self.resume(DebugMode::Continue)?,
            "s"|"step" => self.resume(DebugMode::Step)?,
            "n"|"next" => self.resume(DebugMode::Next)?,
            "finish" => self.resume(DebugMode::Finish)?,
            "istep" => self.resume(DebugMode::Instruction)?,
            "cancel" => {
                self.buffered.clear(); if !self.session.is_terminal()? { self.session.cancel()?; self.session.resume(DebugMode::Continue)?; self.pump()?; }
            },
            "b"|"break" => {
                let id=if let Some((source,line))=argument.rsplit_once(':') {
                    let line=line.parse().map_err(|_|invalid("行号无效"))?;
                    self.session.with_debugger(|d|d.break_at(source,line))??
                } else if let Ok(line)=argument.parse() {
                    let source=self.session.event()?.source.name;
                    self.session.with_debugger(|d|d.break_at(&source,line))??
                } else { self.session.with_debugger(|d|d.break_procedure(argument))?? };
                self.output(&format!("断点 {id}\n"))?;
            },
            "breakpoints" => {
                for breakpoint in self.session.with_debugger(|d|d.breakpoints().to_vec())? {
                    let location=breakpoint.procedure.unwrap_or_else(||format!("{}:{}",breakpoint.source.unwrap_or_default(),breakpoint.line));
                    self.output(&format!("{} {location}\n",breakpoint.id))?;
                }
            },
            "delete" => {
                if argument=="all" { self.session.with_debugger(|d|d.clear_breakpoints())?; }
                else { let id=argument.parse().map_err(|_|invalid("断点编号无效"))?; if !self.session.with_debugger(|d|d.delete(id))? { return Err(invalid("断点不存在")); } }
            },
            "bt"|"backtrace" => self.backtrace(&self.session.snapshot()?)?,
            "frame" => {
                let index=argument.parse::<usize>().map_err(|_|invalid("没有对应调用帧，使用 :bt"))?;
                if index>=self.session.snapshot()?.frames.len() { return Err(invalid("没有对应调用帧，使用 :bt")); }
                self.selected_frame=index; self.output(&format!("frame={index}\n"))?;
            },
            "locals"|"stack" => {
                let snapshot=self.session.snapshot()?;
                let frame=snapshot.frames.get(self.selected_frame).ok_or_else(||invalid("没有对应调用帧，使用 :bt"))?;
                if command=="locals" { for (depth,scope) in frame.environments.iter().enumerate() { self.output(&format!("scope={depth}\n"))?; for (name,value) in scope { self.output(&format!("  {name} = {value}\n"))?; } } }
                else { for (index,value) in frame.operands.iter().enumerate() { self.output(&format!("{index} {value}\n"))?; } }
            },
            "p"|"print" => {
                let snapshot=self.session.snapshot()?;
                let value=snapshot.frames.get(self.selected_frame).and_then(|f|f.environments.iter().find_map(|s|s.get(argument))).or_else(||snapshot.globals.get(argument)).ok_or_else(||invalid("变量不存在"))?;
                self.output(&format!("{argument} = {value}\n"))?;
            },
            "inspect" => self.output(&self.session.inspect(argument,self.selected_frame)?)?,
            "args" => { let snapshot=self.session.snapshot()?; self.output(&format!("scheduled={}\n",snapshot.scheduled_procedure))?; for (i,v) in snapshot.arguments.iter().enumerate() { self.output(&format!("{i} = {v}\n"))?; } },
            "globals" => { for (n,v) in self.session.snapshot()?.globals { if n.contains(argument) { self.output(&format!("{n} = {v}\n"))?; } } },
            "macros" => { for n in self.session.syntax_bindings()? { if n.contains(argument) { self.output(&format!("{n}\n"))?; } } },
            "state"|"stats" => { let s=self.session.snapshot()?; self.output(&format!("engine={} fiber={} state={} paused={}\ninstructions={} budget-remaining={} max-frames={}\nframes={} handlers={} dynamic-winds={} units={} host-operations={} pending={} cleanup-failures={}\n{}\nscheduled={} arguments=[{}] snapshot-truncated={}\n",s.engine,s.fiber,format!("{:?}",self.session.state()?).to_uppercase(),self.session.paused()?,s.instructions,s.budget_remaining,s.max_frames,s.frames.len(),s.handlers,s.winds,s.units,s.operations,s.pending,s.cleanup_failures,s.event,s.scheduled_procedure,s.arguments.join(", "),s.truncated))?; },
            "bytecode" => { for row in self.session.disassemble(argument)? { self.output(&format!("{row}\n"))?; } },
            "source" => {
                let span=self.selected_source()?;
                let source=span.source.as_ref().ok_or_else(||invalid("此位置没有完整源码修订"))?;
                for line in span.line.saturating_sub(3).max(1)..=span.line.saturating_add(3) {if let Some(text)=source.line(line)? {self.output(&format!("{}{} {text}\n",if line==span.line {"> "} else {"  "},line))?;}}
            },
            "expansion" => self.output(&diagnostics::expansions(&self.selected_source()?))?,
            "error" => {
                if let Some(snapshot)=self.session.with_debugger(|d|d.failure_snapshot().cloned())? {
                    self.output(&format!("{}\n",snapshot.failure))?; self.backtrace(&snapshot)?;
                } else { self.output("没有未捕获错误\n")?; }
            },
            "trace" => match argument {
                "on"|"calls" => self.session.with_debugger(|d|d.trace(DebugTrace::Calls))?,
                "instructions" => self.session.with_debugger(|d|d.trace(DebugTrace::Instructions))?,
                "off" => self.session.with_debugger(|d|d.trace(DebugTrace::Off))?,
                "clear" => {self.session.with_debugger(|d|d.clear_history())?; self.last_trace=None;},
                "show" => { for event in self.session.with_debugger(|d|d.history().clone())? { self.output(&format!("{event}\n"))?; } },
                _ => return Err(invalid(":trace calls|instructions|off|show|clear")),
            },
            "history" => { for entry in &self.history { self.output(&format!("{entry}\n"))?; } },
            "budget" => {
                if !argument.is_empty() { let budget=argument.parse::<u64>().map_err(|_|invalid("预算无效"))?; if !(1..=1_000_000_000).contains(&budget) { return Err(invalid("Budget must be 1..1000000000")); } self.session.budget(budget)?; self.budget=budget; }
                self.output(&format!("instruction-budget={}\n",self.budget))?;
            },
            _ => return Err(invalid("未知命令，使用 :help")),
        }
        Ok(())
    }
    fn selected_source(&self) -> Result<parrot_scheme_rust::SourceSpan> {
        let snapshot = self.session.snapshot()?;
        if self.selected_frame == 0 || snapshot.frames.is_empty() {
            Ok(snapshot.event.source)
        } else {
            snapshot
                .frames
                .get(self.selected_frame)
                .map(|frame| frame.source.clone())
                .ok_or_else(|| Error::new(ErrorKind::Range, "没有对应调用帧，使用 :bt"))
        }
    }
}
impl Drop for Repl {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(id) = self.interrupt.take() {
            signal_hook::low_level::unregister(id);
        }
    }
}
