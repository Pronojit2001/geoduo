//! Ties instant grammar, change-gated perception, safety policy, OS execution,
//! and line-by-line streaming providers into one execution gate.

pub mod arbiter;
pub mod reflex;
pub mod settle;
pub mod takeover;

pub use arbiter::{InputArbiter, InputLease};
pub use reflex::{ReflexMatch, match_reflex};
pub use settle::{is_clock_like, snapshot_fingerprint, wait_for_settle};
pub use takeover::TakeoverDetector;

use anyhow::{Result, bail};
use futures::StreamExt;
use geoduo_core::{
    Action, Config, SteeringHub,
    grammar::parse_instant,
    trace::{RunRecord, Span, TraceStore},
};
use geoduo_os::OsBackend;
use geoduo_providers::{Provider, active_provider};
use geoduo_safety::{Decision, SafetyGate, UndoJournal};
use geoduo_vision::Observer;
use geoduo_voice::{PartialSteerer, TextToSpeech};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    DryRun,
    /// Coach mode: narrates each step without injecting OS mouse/keyboard input.
    Guide,
    Live,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub source: String,
    pub actions: Vec<String>,
    pub record: RunRecord,
    /// Time from request start to the first action dispatched (model path only).
    pub ttfa_ms: Option<u128>,
}

impl RunOutcome {
    pub fn first_action_latency_ms(&self) -> Option<u128> {
        self.ttfa_ms
    }
}

/// Cloneable handle for human takeover / voice barge-in from another thread.
#[derive(Clone)]
pub struct InterruptHandle {
    steering: SteeringHub,
    os: Arc<OsBackend>,
    tts: Option<Arc<dyn TextToSpeech>>,
    preempted: Arc<AtomicBool>,
}

impl InterruptHandle {
    /// Cancel the active run, release held keys, and silence spoken replies.
    pub fn cancel(&self) {
        self.steering.cancel();
        self.preempted.store(true, Ordering::Release);
        let _ = self.os.input().release_all_keys();
        if let Some(tts) = &self.tts {
            let _ = tts.stop();
        }
    }

    pub fn was_preempted(&self) -> bool {
        self.preempted.load(Ordering::Acquire)
    }
}

/// One execution gate for local grammar, streaming providers, and future MCP/macro inputs.
pub struct AgentLoop {
    cfg: Config,
    os: Arc<OsBackend>,
    gate: SafetyGate,
    journal: UndoJournal,
    interrupt: InterruptHandle,
    steerer: PartialSteerer,
    observer: Observer,
    provider: Box<dyn Provider>,
    traces: Option<TraceStore>,
    arbiter: InputArbiter,
    running: Arc<AtomicBool>,
}

struct RunningGuard(Arc<AtomicBool>);
impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct WatcherGuard {
    done: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Drop for WatcherGuard {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl AgentLoop {
    pub fn new(cfg: Config, gate: SafetyGate, mode: ExecutionMode) -> Result<Self> {
        let traces = if cfg.record_traces {
            Some(TraceStore::new(Config::traces_dir()?)?)
        } else {
            None
        };
        let provider = active_provider(&cfg)?;
        let _ = mode; // safety confirmation policy is owned by `gate`
        Self::assemble(cfg, gate, provider, traces)
    }

    pub fn with_provider(
        cfg: Config,
        gate: SafetyGate,
        provider: Box<dyn Provider>,
    ) -> Result<Self> {
        let traces = if cfg.record_traces {
            Some(TraceStore::new(Config::traces_dir()?)?)
        } else {
            None
        };
        Self::assemble(cfg, gate, provider, traces)
    }

    fn assemble(
        cfg: Config,
        gate: SafetyGate,
        provider: Box<dyn Provider>,
        traces: Option<TraceStore>,
    ) -> Result<Self> {
        let steering = SteeringHub::new();
        let steerer = PartialSteerer::new(steering.clone(), 3);
        let os = Arc::new(OsBackend::new());
        let observer = Observer::new(os.clone(), cfg.clone());
        let journal = if traces.is_some() {
            Config::undo_path()
                .ok()
                .and_then(|p| UndoJournal::load(&p, 128).ok())
                .unwrap_or_else(|| UndoJournal::new(128))
        } else {
            UndoJournal::new(128)
        };
        Ok(Self {
            cfg,
            os: os.clone(),
            interrupt: InterruptHandle {
                steering,
                os,
                tts: None,
                preempted: Arc::new(AtomicBool::new(false)),
            },
            gate,
            journal,
            steerer,
            observer,
            provider,
            traces,
            arbiter: InputArbiter::new(),
            running: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Attach a spoken-reply backend for `say` actions (full-duplex TTS).
    pub fn with_tts(mut self, tts: Arc<dyn TextToSpeech>) -> Self {
        self.interrupt.tts = Some(tts);
        self
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Cloneable handle so voice / UI threads can barge in on an active run.
    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.interrupt.clone()
    }

    pub fn steering(&self) -> &SteeringHub {
        &self.interrupt.steering
    }
    /// Feed a partial ASR transcript; returns a steering update every ~3 words.
    pub fn on_voice_partial(&mut self, transcript: &str) -> Option<String> {
        self.steerer.on_partial(transcript)
    }
    pub fn on_voice_final(&mut self, transcript: &str) {
        self.steerer.on_final(transcript);
    }
    pub fn provider_name(&self) -> String {
        self.provider.info().name
    }
    /// Attach a shared `InputArbiter` so parallel per-app agents never interleave OS input.
    pub fn with_arbiter(mut self, arbiter: InputArbiter) -> Self {
        self.arbiter = arbiter;
        self
    }

    pub fn arbiter(&self) -> &InputArbiter {
        &self.arbiter
    }

    pub fn journal(&self) -> &UndoJournal {
        &self.journal
    }

    /// Pop and execute the most recent reversible action from the undo journal.
    pub fn undo_last(&mut self, mode: ExecutionMode) -> Result<Option<String>> {
        let Some(action) = self.journal.pop_undo() else {
            return Ok(None);
        };
        let caption = action.caption();
        dispatch_action(
            &self.gate,
            &mut self.journal,
            &self.os,
            self.interrupt.tts.as_deref(),
            &action,
            mode,
            false,
        )?;
        if mode == ExecutionMode::Live
            && let Ok(path) = Config::undo_path()
        {
            let _ = self.journal.save(&path);
        }
        Ok(Some(caption))
    }

    /// Runs a user request through Tier 0 grammar first; on a miss, takes one
    /// change-gated observation and executes provider action lines as they arrive.
    pub fn run(&mut self, request: &str, mode: ExecutionMode) -> Result<RunOutcome> {
        self.run_inner(request, mode, &mut None)
    }

    /// Streaming variant that notifies a callback the instant each action line
    /// is dispatched (for live HUD / voice feedback).
    pub fn run_streaming(
        &mut self,
        request: &str,
        mode: ExecutionMode,
        mut on_action: impl FnMut(&str),
    ) -> Result<RunOutcome> {
        self.run_inner(request, mode, &mut Some(&mut on_action))
    }

    fn run_inner(
        &mut self,
        request: &str,
        mode: ExecutionMode,
        on_action: &mut Option<&mut dyn FnMut(&str)>,
    ) -> Result<RunOutcome> {
        let _guard = RunningGuard(self.running.clone());
        self.running.store(true, Ordering::Release);
        self.interrupt.preempted.store(false, Ordering::Release);
        let steering = self.interrupt.steering.clone();
        steering.reset();
        let done = Arc::new(AtomicBool::new(false));
        let watcher = WatcherGuard {
            done: done.clone(),
            handle: Some(self.spawn_preempt_watcher(done)),
        };
        let mut record = RunRecord::new(request, "tier0");
        let mut actions = Vec::new();
        let start = Instant::now();
        let mut first_action_ms: Option<u128> = None;

        let t0 = Instant::now();
        let instant = parse_instant(request, &self.cfg);
        record.spans.push(Span {
            name: "grammar".into(),
            start_ms: t0.duration_since(start).as_millis(),
            duration_ms: t0.elapsed().as_millis(),
            detail: instant
                .as_ref()
                .map(|a| format!("{} instant actions", a.len())),
        });

        let mut reflex_hit: Option<ReflexMatch> = None;
        if instant.is_none()
            && let Ok(tree) = self.os.accessibility().dump_active()
        {
            let t_ref = Instant::now();
            reflex_hit = match_reflex(request, &tree);
            if let Some(m) = &reflex_hit {
                record.source = "reflex".into();
                record.spans.push(Span {
                    name: "reflex".into(),
                    start_ms: t_ref.duration_since(start).as_millis(),
                    duration_ms: t_ref.elapsed().as_millis(),
                    detail: Some(format!("matched #{} ({})", m.id, m.name)),
                });
            }
        }

        if let Some(planned) = instant {
            for action in planned {
                if self.interrupt.steering.is_cancelled()
                    || matches!(action, Action::Stop)
                    || !dispatch_current(
                        &self.gate,
                        &mut self.journal,
                        &self.os,
                        &self.arbiter,
                        &steering,
                        self.interrupt.tts.as_deref(),
                        &action,
                        mode,
                        &mut record,
                        &mut actions,
                        start,
                        &mut first_action_ms,
                        &mut *on_action,
                    )?
                {
                    break;
                }
            }
        } else if let Some(m) = reflex_hit {
            let _ = dispatch_current(
                &self.gate,
                &mut self.journal,
                &self.os,
                &self.arbiter,
                &steering,
                self.interrupt.tts.as_deref(),
                &m.action,
                mode,
                &mut record,
                &mut actions,
                start,
                &mut first_action_ms,
                &mut *on_action,
            )?;
        } else {
            record.source = self.provider.info().name.clone();
            let max_steps = self.cfg.max_steps.max(1);
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;

            for step in 1..=max_steps {
                if steering.is_cancelled() || self.interrupt.was_preempted() {
                    record.outcome = "stopped".into();
                    break;
                }
                let before_fp = if mode == ExecutionMode::Live {
                    settle::snapshot_fingerprint(&self.os)
                } else {
                    None
                };
                let t1 = Instant::now();
                let mut context = self.observe();
                if let Some(mem) = load_memory_hint() {
                    context.push_str(&format!("\n\nUser memory:\n{mem}"));
                }
                if !actions.is_empty() {
                    context.push_str(&format!(
                        "\n\nStep {step}/{max_steps}. Actions already executed:\n- {}",
                        actions.join("\n- ")
                    ));
                }
                record.spans.push(Span {
                    name: format!("observe-{step}"),
                    start_ms: t1.duration_since(start).as_millis(),
                    duration_ms: t1.elapsed().as_millis(),
                    detail: Some("change-gated screen + UIA delta".into()),
                });

                let before_count = actions.len();
                let stream_start = Instant::now();
                let mut line_buf = String::new();
                let mut finished = false;
                let mut provider_span = Span {
                    name: format!("provider-stream-{step}"),
                    start_ms: stream_start.duration_since(start).as_millis(),
                    duration_ms: 0,
                    detail: None,
                };

                rt.block_on(async {
                    let stream = self.provider.stream_text(request, &context);
                    futures::pin_mut!(stream);
                    while let Some(chunk) = stream.next().await {
                        let chunk = chunk?;
                        line_buf.push_str(&chunk);
                        while let Some(pos) = line_buf.find('\n') {
                            let line: String = line_buf.drain(..=pos).collect();
                            let stopped = handle_stream_line(
                                &line,
                                &self.gate,
                                &mut self.journal,
                                &self.os,
                                &self.arbiter,
                                &steering,
                                self.interrupt.tts.as_deref(),
                                mode,
                                &mut record,
                                &mut actions,
                                start,
                                &mut first_action_ms,
                                &mut *on_action,
                            )?;
                            if stopped {
                                finished = true;
                                break;
                            }
                        }
                        if finished || steering.is_cancelled() || record.outcome == "stopped" {
                            break;
                        }
                    }
                    Ok::<_, anyhow::Error>(())
                })?;
                if !finished && !line_buf.trim().is_empty() && !steering.is_cancelled() {
                    finished = handle_stream_line(
                        &line_buf,
                        &self.gate,
                        &mut self.journal,
                        &self.os,
                        &self.arbiter,
                        &steering,
                        self.interrupt.tts.as_deref(),
                        mode,
                        &mut record,
                        &mut actions,
                        start,
                        &mut first_action_ms,
                        &mut *on_action,
                    )?;
                }
                provider_span.duration_ms = stream_start.elapsed().as_millis();
                provider_span.detail = Some(format!(
                    "{} actions dispatched live (step {step}/{max_steps})",
                    actions.len() - before_count
                ));
                record.spans.push(provider_span);

                let saw_done = record
                    .raw_actions
                    .iter()
                    .skip(before_count)
                    .any(|a| matches!(a, Action::Done { .. }));
                if finished
                    || saw_done
                    || actions.len() == before_count
                    || steering.is_cancelled()
                    || record.outcome == "stopped"
                    || matches!(mode, ExecutionMode::DryRun | ExecutionMode::Guide)
                {
                    break;
                }
                // Adaptive settle: wait only until the UI meaningfully changes (ignoring clocks).
                let settled_ms = settle::wait_for_settle(
                    &self.os,
                    before_fp,
                    std::time::Duration::from_millis(900),
                );
                record.spans.push(Span {
                    name: format!("settle-{step}"),
                    start_ms: start.elapsed().as_millis().saturating_sub(settled_ms),
                    duration_ms: settled_ms,
                    detail: Some("adaptive UIA delta settle".into()),
                });
            }
        }

        drop(watcher);
        if self.interrupt.was_preempted() {
            record.outcome = "stopped".into();
        } else if record.outcome == "running" {
            record.outcome = "ok".into();
        }
        if let Some(store) = &self.traces {
            let _ = store.append(&record);
            append_session_log(&record, mode);
            if mode == ExecutionMode::Live
                && let Ok(path) = Config::undo_path()
            {
                let _ = self.journal.save(&path);
            }
        }
        Ok(RunOutcome {
            source: record.source.clone(),
            actions,
            record,
            ttfa_ms: first_action_ms,
        })
    }

    /// Execute one streaming action line immediately (manual / MCP entry point).
    pub fn dispatch_line(&mut self, line: &str, mode: ExecutionMode) -> Result<String> {
        let action: Action = line.parse()?;
        let caption = action.caption();
        dispatch_action(
            &self.gate,
            &mut self.journal,
            &self.os,
            self.interrupt.tts.as_deref(),
            &action,
            mode,
            true,
        )?;
        Ok(caption)
    }

    fn observe(&mut self) -> String {
        match self.observer.tick() {
            Ok(obs) => obs.context(),
            Err(_) => format!("Window: {}", window_label(&self.os)),
        }
    }

    /// Watches for Esc×2 while an agent run is active; human input wins immediately.
    fn spawn_preempt_watcher(&self, done: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
        let os = self.os.clone();
        let handle = self.interrupt.clone();
        let window_ms = self.cfg.double_esc_ms;
        std::thread::Builder::new()
            .name("geoduo-preempt".into())
            .spawn(move || {
                while !done.load(Ordering::Acquire)
                    && !handle.was_preempted()
                    && !handle.steering.is_cancelled()
                {
                    if os.hotkey().double_esc(window_ms) {
                        handle.cancel();
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            })
            .expect("failed to spawn preempt watcher")
    }
}

/// One compact change-gated observation, for diagnostics and CLI inspection.
pub fn observe_once(os: &Arc<OsBackend>, cfg: &Config) -> Result<String> {
    let mut observer = Observer::new(os.clone(), cfg.clone());
    Ok(observer.tick()?.context())
}

#[allow(clippy::too_many_arguments)]
fn handle_stream_line(
    line: &str,
    gate: &SafetyGate,
    journal: &mut UndoJournal,
    os: &Arc<OsBackend>,
    arbiter: &InputArbiter,
    steering: &SteeringHub,
    tts: Option<&dyn TextToSpeech>,
    mode: ExecutionMode,
    record: &mut RunRecord,
    actions: &mut Vec<String>,
    start: Instant,
    first_action_ms: &mut Option<u128>,
    on_action: &mut Option<&mut dyn FnMut(&str)>,
) -> Result<bool> {
    let line = line.trim().trim_start_matches('`').trim();
    if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("json") {
        return Ok(false);
    }
    let action: Action = line
        .parse()
        .map_err(|e| anyhow::anyhow!("invalid action line '{line}': {e}"))?;
    if steering.is_cancelled() || matches!(action, Action::Stop) {
        record.outcome = "stopped".into();
        return Ok(true);
    }
    let stopped = !dispatch_current(
        gate,
        journal,
        os,
        arbiter,
        steering,
        tts,
        &action,
        mode,
        record,
        actions,
        start,
        first_action_ms,
        &mut *on_action,
    )?;
    Ok(stopped)
}

#[allow(clippy::too_many_arguments)]
fn dispatch_current(
    gate: &SafetyGate,
    journal: &mut UndoJournal,
    os: &Arc<OsBackend>,
    arbiter: &InputArbiter,
    steering: &SteeringHub,
    tts: Option<&dyn TextToSpeech>,
    action: &Action,
    mode: ExecutionMode,
    record: &mut RunRecord,
    actions: &mut Vec<String>,
    start: Instant,
    first_action_ms: &mut Option<u128>,
    on_action: &mut Option<&mut dyn FnMut(&str)>,
) -> Result<bool> {
    if steering.is_cancelled() || matches!(action, Action::Stop) {
        record.outcome = "stopped".into();
        return Ok(false);
    }
    let t = Instant::now();
    let caption = action.caption();
    let _lease = if mode == ExecutionMode::Live {
        match arbiter.acquire("agent-loop") {
            Some(lease) => Some(lease),
            None => {
                record.outcome = "stopped".into();
                return Ok(false);
            }
        }
    } else {
        None
    };
    dispatch_action(gate, journal, os, tts, action, mode, true)?;
    if first_action_ms.is_none() {
        *first_action_ms = Some(t.duration_since(start).as_millis());
    }
    actions.push(caption.clone());
    record.actions.push(caption.clone());
    record.raw_actions.push(action.clone());
    record.spans.push(Span {
        name: "dispatch".into(),
        start_ms: t.duration_since(start).as_millis(),
        duration_ms: t.elapsed().as_millis(),
        detail: Some(caption.clone()),
    });
    if let Some(cb) = on_action {
        cb(&caption);
    }
    Ok(true)
}

fn window_label(os: &OsBackend) -> String {
    os.windows()
        .active_window()
        .map(|w| format!("{} [{}]", w.title, w.class))
        .unwrap_or_else(|_| "<unknown>".into())
}

fn load_memory_hint() -> Option<String> {
    let path = Config::dir().ok()?.join("memory").join("memory.md");
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && *l != "Preferences and durable facts.")
        .collect::<Vec<_>>()
        .join("\n");
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(600).collect())
}

fn append_session_log(record: &RunRecord, mode: ExecutionMode) {
    let Ok(dir) = Config::dir().map(|d| d.join("memory")) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("session-log.md");
    let mode_str = match mode {
        ExecutionMode::DryRun => "preview",
        ExecutionMode::Guide => "guide",
        ExecutionMode::Live => "drive",
    };
    let line = format!(
        "- [{}] ({mode_str}, {}, {} steps) `{}` → {}\n",
        record.started_at.format("%Y-%m-%d %H:%M:%S"),
        record.source,
        record.actions.len(),
        record.request.replace('\n', " "),
        record.outcome
    );
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

fn dispatch_action(
    gate: &SafetyGate,
    journal: &mut UndoJournal,
    os: &OsBackend,
    tts: Option<&dyn TextToSpeech>,
    action: &Action,
    mode: ExecutionMode,
    record_undo: bool,
) -> Result<()> {
    let window = window_label(os);
    let decision = gate.authorize(action, &window)?;
    if let Decision::Denied(reason) = decision {
        bail!("safety gate denied '{}': {reason}", action.caption());
    }
    if record_undo && matches!(decision, Decision::AllowAndRecord) && mode == ExecutionMode::Live {
        journal.record(action.clone());
    }
    if let (ExecutionMode::Live | ExecutionMode::Guide, Action::Say { text }, Some(tts)) =
        (mode, action, tts)
    {
        tts.speak(text, true)?;
    }
    if matches!(mode, ExecutionMode::DryRun | ExecutionMode::Guide) {
        return Ok(());
    }
    execute_os(os, action)
}

/// Dispatch a policy-approved action to the native OS backend.
pub fn execute_os(os: &OsBackend, action: &Action) -> Result<()> {
    let input = os.input();
    let windows = os.windows();
    match action {
        Action::Click { .. } => {
            let resolved = resolve_pointer(action, os)?;
            if let Action::Click {
                x,
                y,
                button,
                count,
            } = resolved
            {
                input.click(x, y, button, count)?;
            }
            Ok(())
        }
        Action::Drag { x1, y1, x2, y2 } => input.drag(*x1, *y1, *x2, *y2),
        Action::Scroll { dx, dy } => input.scroll(*dx, *dy),
        Action::Type { text } => input.type_text(text),
        Action::Press { combo } => input.press_combo(combo),
        Action::Hold { combo } => input.hold_combo(combo),
        Action::Release { combo } => input.release_combo(combo),
        Action::Invoke { id } => {
            let name = os.accessibility().invoke(*id)?;
            tracing::info!(id, name, "invoked accessibility control");
            Ok(())
        }
        Action::Wait { ms } => {
            std::thread::sleep(std::time::Duration::from_millis((*ms).min(10_000)));
            Ok(())
        }
        Action::OpenApp { name } | Action::OpenPath { path: name } => windows.open_target(name),
        Action::OpenUrl { url } => windows.open_target(url),
        Action::FocusApp { name } => {
            windows.focus_window(name)?;
            Ok(())
        }
        Action::NextTab => input.press_combo("ctrl+tab"),
        Action::PrevTab => input.press_combo("ctrl+shift+tab"),
        Action::CloseTab => input.press_combo("ctrl+w"),
        Action::Volume { percent } => input.set_volume(*percent),
        Action::Label { .. } | Action::Say { .. } | Action::HideHud | Action::ShowHud => Ok(()),
        Action::Stop => input.release_all_keys(),
        Action::Done { .. } => Ok(()),
    }
}

/// Convenience for CLI single-action execution (absolute pointer fallback for bare "click").
pub fn resolve_pointer(action: &Action, os: &OsBackend) -> Result<Action> {
    if let Action::Click {
        x: i32::MIN,
        y: i32::MIN,
        button,
        count,
    } = action
    {
        let (x, y) = os.input().cursor_pos()?;
        Ok(Action::Click {
            x,
            y,
            button: *button,
            count: *count,
        })
    } else {
        Ok(action.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geoduo_providers::DemoProvider;
    use geoduo_safety::AutoDeny;

    #[test]
    fn streaming_provider_dispatches_lines_immediately() {
        let cfg = Config {
            record_traces: false,
            ..Config::default()
        };
        let gate = SafetyGate::new(cfg.clone(), Box::new(AutoDeny));
        let mut agent = AgentLoop::with_provider(cfg, gate, Box::new(DemoProvider)).unwrap();
        let mut live = Vec::new();
        let outcome = agent
            .run_streaming("find the blue button", ExecutionMode::DryRun, |a| {
                live.push(a.to_string())
            })
            .unwrap();
        assert_eq!(outcome.source, "demo");
        assert_eq!(live.len(), 2);
        assert!(live[0].starts_with("label"));
        assert_eq!(live[1], "done: demo");
        assert!(outcome.first_action_latency_ms().is_some());
    }
}
