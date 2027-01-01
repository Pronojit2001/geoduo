mod app;
mod hud;
mod mcp;
mod notch;
mod settings;
mod tray;
mod voice_setup;
mod welcome;

use anyhow::Result;
use clap::{Parser, Subcommand};
use geoduo_agent::{AgentLoop, ExecutionMode};
use geoduo_core::{
    Action, Config, EvalReport, EvalResult, EvalTask, MacroStore, builtin_suite, compile_trace,
    grammar::parse_instant, trace::TraceStore,
};
use geoduo_os::OsBackend;
use geoduo_providers::{ACTION_SYSTEM_PROMPT, active_provider};
use geoduo_safety::{AutoAllow, AutoDeny, Confirmation, SafetyGate, UndoJournal};
use geoduo_voice::{
    AsrConfig, PcmSource, StreamingAsr, VadEvent, VadSegmenter, WhisperAsr, encode_wav_pcm16,
    pcm16_rms,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(
    name = "geoduo",
    version,
    about = "Open-source real-time voice and screen desktop agent"
)]
struct Cli {
    /// Emit structured logs for debugging.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Offline self-check of core subsystems (no OS interaction, no network).
    SelfCheck,
    /// Readiness diagnostics for the current machine and configuration.
    Doctor,
    /// Show instant actions parsed without a model (or fall back notice).
    Grammar { request: String },
    /// Execute a request, passing every action through the local safety gate.
    Run {
        request: String,
        /// Print actions without touching the desktop (default).
        #[arg(long)]
        dry_run: bool,
        /// Coach mode: narrate and speak steps without clicking or typing.
        #[arg(long)]
        guide: bool,
        /// Actually dispatch approved actions to the OS.
        #[arg(long)]
        live: bool,
        /// Auto-approve high-risk Confirm prompts (only valid with --live).
        #[arg(long)]
        allow_confirm: bool,
    },
    /// Dump the active window's compact accessibility tree with #id references.
    UiaDump,
    /// Take a change-gated observation (dirty tiles + redacted UIA context).
    Observe,
    /// Run continuous change-gated perception and listen for the global hotkey.
    Daemon {
        /// Stop after this many seconds (0 = until Esc×2 or Ctrl+C).
        #[arg(long, default_value_t = 0)]
        seconds: u64,
        /// Observation tick interval in milliseconds.
        #[arg(long, default_value_t = 250)]
        interval_ms: u64,
    },
    /// Full-duplex voice loop: live microphone VAD, streaming ASR, spoken replies.
    Voice {
        /// Capture and segment speech locally; do not send audio or speak.
        #[arg(long)]
        dry_run: bool,
        /// Stop after this many seconds (0 = until Esc×2 or Ctrl+C).
        #[arg(long, default_value_t = 0)]
        seconds: u64,
    },
    /// Capture the primary screen to a PNG file.
    Capture {
        #[arg(default_value = "capture.png")]
        output: String,
    },
    /// Measure local grammar, policy, and OS perception latencies.
    Bench {
        #[arg(default_value_t = 25)]
        iterations: usize,
    },
    /// Summarize recorded JSONL traces into a Markdown report.
    Replay {
        #[arg(default_value = "trace-report.md")]
        output: String,
    },
    /// Inspect or roll back the most recent reversible action.
    Undo {
        /// List recorded undo history without executing anything.
        #[arg(long)]
        list: bool,
        /// Show the inverse action without touching the desktop (default).
        #[arg(long)]
        dry_run: bool,
        /// Actually execute the inverse action on the OS.
        #[arg(long)]
        live: bool,
    },
    /// Compile, list, or replay reusable macros from recorded traces.
    Macro {
        #[command(subcommand)]
        action: MacroCommand,
    },
    /// Run a Realtime-Bench / OSWorld-style evaluation suite.
    Eval {
        /// "builtin" or path to a JSON array of EvalTask entries.
        #[arg(long, default_value = "builtin")]
        suite: String,
        /// Optional Markdown report path.
        #[arg(long)]
        output: Option<String>,
    },
    /// Compact HUD status snapshot (window, policy, provider, voice, macros, undo).
    Status,
    /// Launch the native Windows desktop app (also default when run with no args).
    App,
    /// Show the MacBook-Pro-style Dynamic Notch docked at top-center.
    Notch,
    /// Show the native Windows floating HUD pill (click, Esc, or timeout to close).
    Hud {
        /// Auto-close after this many seconds (0 = stay open until clicked/Esc).
        #[arg(long, default_value_t = 0)]
        seconds: u64,
    },
    /// Open the first-time setup / onboarding wizard.
    Welcome,
    /// Open the native GUI Settings window (Ollama, LM Studio, OpenAI, voice, hotkey).
    Settings,
    /// Run the GeoDUO system tray icon (HUD, Settings, Confirm dialog, Exit).
    Tray,
    /// Configure or download a local offline whisper.cpp voice sidecar.
    VoiceSetup {
        /// Whisper model name (e.g. tiny.en, base.en, small.en).
        #[arg(long, default_value = "base.en")]
        model: String,
        /// Only check status without modifying config or downloading.
        #[arg(long)]
        check: bool,
        /// Download the ggml model file via curl.exe if missing.
        #[arg(long)]
        download: bool,
    },
    /// Run a stdio JSON-RPC 2.0 MCP server for coding agents (dry-run by default).
    Mcp,
    /// Show the compact system prompt used for streaming action lines.
    Prompt,
}

#[derive(Subcommand)]
enum MacroCommand {
    /// Compile the latest (or specified) trace into a reusable macro.
    Compile {
        name: String,
        #[arg(long)]
        run_id: Option<String>,
    },
    /// List saved macros.
    List,
    /// Execute a saved macro through the local safety gate.
    Run {
        name: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        live: bool,
        #[arg(long)]
        allow_confirm: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(if cli.verbose { "debug" } else { "warn" })
        .with_target(false)
        .init();

    match cli.command.unwrap_or(Command::App) {
        Command::App => app::launch(),
        Command::SelfCheck => self_check(),
        Command::Doctor => doctor(),
        Command::Grammar { request } => grammar(&request),
        Command::Run {
            request,
            dry_run,
            guide,
            live,
            allow_confirm,
        } => {
            let mode = if live && !dry_run && !guide {
                ExecutionMode::Live
            } else if guide && !dry_run {
                ExecutionMode::Guide
            } else {
                ExecutionMode::DryRun
            };
            if allow_confirm && !matches!(mode, ExecutionMode::Live) {
                anyhow::bail!("--allow-confirm requires --live");
            }
            run(&request, mode, allow_confirm)
        }
        Command::UiaDump => uia_dump(),
        Command::Observe => observe(),
        Command::Daemon {
            seconds,
            interval_ms,
        } => daemon(seconds, interval_ms),
        Command::Voice { dry_run, seconds } => voice(dry_run, seconds),
        Command::Capture { output } => capture(&output),
        Command::Bench { iterations } => bench(iterations),
        Command::Replay { output } => replay(&output),
        Command::Undo {
            list,
            dry_run,
            live,
        } => {
            let mode = if live && !dry_run {
                ExecutionMode::Live
            } else {
                ExecutionMode::DryRun
            };
            undo(list, mode)
        }
        Command::Macro { action } => match action {
            MacroCommand::Compile { name, run_id } => macro_compile(&name, run_id.as_deref()),
            MacroCommand::List => macro_list(),
            MacroCommand::Run {
                name,
                dry_run,
                live,
                allow_confirm,
            } => {
                let mode = if live && !dry_run {
                    ExecutionMode::Live
                } else {
                    ExecutionMode::DryRun
                };
                if allow_confirm && !matches!(mode, ExecutionMode::Live) {
                    anyhow::bail!("--allow-confirm requires --live");
                }
                macro_run(&name, mode, allow_confirm)
            }
        },
        Command::Eval { suite, output } => eval_suite(&suite, output.as_deref()),
        Command::Status => status(),
        Command::Notch => {
            let cfg = Config::load()?;
            let provider = active_provider(&cfg)
                .map(|p| p.info().name)
                .unwrap_or_else(|_| "demo".into());
            notch::show(&cfg.hotkey, &provider)
        }
        Command::Hud { seconds } => {
            let cfg = Config::load()?;
            let provider = active_provider(&cfg)
                .map(|p| p.info().name)
                .unwrap_or_else(|_| "demo".into());
            hud::show(&cfg.hotkey, &provider, seconds)
        }
        Command::Welcome => welcome::show(),
        Command::Settings => settings::show(),
        Command::Tray => {
            let cfg = Config::load()?;
            let provider = active_provider(&cfg)
                .map(|p| p.info().name)
                .unwrap_or_else(|_| "demo".into());
            tray::run_tray(&cfg.hotkey, &provider)
        }
        Command::VoiceSetup {
            model,
            check,
            download,
        } => voice_setup::run(Some(&model), check, download),
        Command::Mcp => mcp::serve(),
        Command::Prompt => {
            println!("{}", ACTION_SYSTEM_PROMPT);
            Ok(())
        }
    }
}

fn self_check() -> Result<()> {
    let cfg = Config::default();
    let samples = [
        ("scroll down", true),
        ("next tab", true),
        ("open calculator and scroll down", true),
        ("stop listening", true),
        ("delete the report", false),
        ("send an email to Bob", false),
        ("book a flight to Paris", false),
    ];
    for (input, expect_instant) in samples {
        let got = parse_instant(input, &cfg).is_some();
        anyhow::ensure!(
            got == expect_instant,
            "grammar mismatch for '{input}': got {got}, expected {expect_instant}"
        );
    }
    let gate = SafetyGate::with_config(cfg.clone());
    let press = Action::Press {
        combo: "enter".into(),
    };
    anyhow::ensure!(
        matches!(
            gate.authorize(&press, "Notepad")?,
            geoduo_safety::Decision::Denied(_)
        ),
        "Confirm gate must deny irreversible actions by default"
    );
    anyhow::ensure!(
        matches!(
            gate.authorize(&press, "1Password")?,
            geoduo_safety::Decision::Denied(_)
        ),
        "excluded apps must be denied"
    );
    println!("GeoDUO self-check: OK (grammar, safety gate, exclusions)");
    println!("config dir: {}", Config::dir()?.display());
    Ok(())
}

fn doctor() -> Result<()> {
    let cfg = Config::load()?;
    let os = OsBackend::new();
    println!("GeoDUO doctor");
    println!("  config:        {}", Config::path()?.display());
    println!("  policy:        {}", cfg.config_for_display());
    match os.windows().active_window() {
        Ok(w) => println!("  active window: {} [{}]", w.title, w.class),
        Err(e) => println!("  active window: unavailable ({e})"),
    }
    match os.windows().list_windows() {
        Ok(list) => println!("  visible windows: {}", list.len()),
        Err(e) => println!("  visible windows: unavailable ({e})"),
    }
    match os.capture().capture_screen() {
        Ok(img) => println!("  screen capture: {}x{} RGBA", img.width(), img.height()),
        Err(e) => println!("  screen capture: unavailable ({e})"),
    }
    match os.accessibility().dump_active() {
        Ok(tree) => println!(
            "  accessibility:  {} nodes, ~{} tokens",
            tree.node_count(),
            tree.estimated_tokens
        ),
        Err(e) => println!("  accessibility:  unavailable ({e})"),
    }
    match active_provider(&cfg).map(|p| p.info()) {
        Ok(info) => println!(
            "  provider:      {}{}",
            info.name,
            info.endpoint
                .as_deref()
                .map(|e| format!(" @ {e}"))
                .unwrap_or_else(
                    || " (offline demo; configure endpoint/model in config.json)".into()
                )
        ),
        Err(e) => println!("  provider:      unavailable ({e})"),
    }
    println!("  discovered providers & CLIs:");
    for item in geoduo_providers::discover_all() {
        println!(
            "    - {} ({}): {}",
            item.name,
            item.kind,
            if item.ready { "READY" } else { "not found" }
        );
    }
    println!("  traces:        {}", Config::traces_dir()?.display());
    Ok(())
}

fn grammar(request: &str) -> Result<()> {
    let cfg = Config::load()?;
    match parse_instant(request, &cfg) {
        Some(actions) => {
            println!("tier0 (zero-LLM, 0 network calls):");
            for a in actions {
                println!("  - {}", a.caption());
            }
        }
        None => println!("no instant match — routed to provider (streaming action lines)"),
    }
    Ok(())
}

struct CliConfirm {
    prompt: bool,
}
impl Confirmation for CliConfirm {
    fn confirm(&self, action: &Action, risk: geoduo_safety::Risk) -> bool {
        if !self.prompt {
            return false;
        }
        println!("[CONFIRM] {:?} action: {}", risk, action.caption());
        print!("Allow this action? [y/N] ");
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            return false;
        }
        line.trim().eq_ignore_ascii_case("y")
    }
}

fn run(request: &str, mode: ExecutionMode, allow_confirm: bool) -> Result<()> {
    let cfg = Config::load()?;
    let confirm: Box<dyn Confirmation> = if allow_confirm {
        Box::new(AutoAllow)
    } else {
        Box::new(CliConfirm {
            prompt: matches!(mode, ExecutionMode::Live),
        })
    };
    let gate = SafetyGate::new(cfg.clone(), confirm);
    let mut loop_ = AgentLoop::new(cfg, gate, mode)?;
    println!(
        "mode:   {}",
        match mode {
            ExecutionMode::Live => "live (drive)",
            ExecutionMode::Guide => "guide (coach)",
            ExecutionMode::DryRun => "dry-run (preview)",
        }
    );
    println!("actions (dispatched as each line arrives):");
    let mut printed = 0;
    let outcome = loop_.run_streaming(request, mode, |a| {
        printed += 1;
        println!("  {}. {a}", printed);
    })?;
    if outcome.actions.is_empty() {
        println!("  (none)");
    }
    println!("source: {}", outcome.source);
    println!("outcome: {}", outcome.record.outcome);
    if let Some(ms) = outcome.first_action_latency_ms() {
        println!("time to first action: {ms} ms");
    }
    println!(
        "tier0 latency: {} ms",
        outcome
            .record
            .spans
            .first()
            .map(|s| s.duration_ms)
            .unwrap_or(0)
    );
    Ok(())
}

fn uia_dump() -> Result<()> {
    let cfg = Config::load()?;
    let os = OsBackend::new();
    if let Ok(active) = os.windows().active_window()
        && geoduo_vision::is_excluded(&active.title, &cfg.excluded_apps)
    {
        anyhow::bail!("active window is in excluded_apps; accessibility inspection blocked");
    }
    let tree = os.accessibility().dump_active()?;
    println!("app: {}", tree.app);
    println!("estimated tokens: {}", tree.estimated_tokens);
    println!("{}", serde_json::to_string_pretty(&tree.nodes)?);
    Ok(())
}

fn observe() -> Result<()> {
    let cfg = Config::load()?;
    let os = std::sync::Arc::new(OsBackend::new());
    println!("{}", geoduo_agent::observe_once(&os, &cfg)?);
    Ok(())
}

fn daemon(seconds: u64, interval_ms: u64) -> Result<()> {
    let cfg = Config::load()?;
    let os = std::sync::Arc::new(OsBackend::new());
    os.hotkey().register(&cfg.hotkey)?;
    let mut observer = geoduo_vision::Observer::new(os.clone(), cfg.clone());
    let start = Instant::now();
    let interval = interval_ms.clamp(50, 5_000);
    let mut ticks = 0usize;
    let mut changes = 0usize;
    println!(
        "GeoDUO daemon: hotkey={} interval={}ms (Esc×2 to stop)",
        cfg.hotkey, interval
    );
    loop {
        if os.hotkey().double_esc(cfg.double_esc_ms) {
            println!("stopped by Esc×2");
            break;
        }
        if seconds > 0 && start.elapsed().as_secs() >= seconds {
            println!("stopped after {seconds}s ({ticks} ticks, {changes} changed)");
            break;
        }
        if os.hotkey().wait(interval as u32)? {
            println!("[hotkey] type a command and press Enter (blank to cancel):");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let line = line.trim();
            if line.is_empty() {
                println!("[hotkey] cancelled");
                continue;
            }
            let gate = SafetyGate::new(cfg.clone(), Box::new(CliConfirm { prompt: true }));
            let mut agent = AgentLoop::new(cfg.clone(), gate, ExecutionMode::Live)?;
            let outcome =
                agent.run_streaming(line, ExecutionMode::Live, |a| println!("  -> {a}"))?;
            println!(
                "[done] {} ({} actions, source {})",
                outcome.record.outcome,
                outcome.actions.len(),
                outcome.source
            );
            continue;
        }
        match observer.tick() {
            Ok(obs) => {
                ticks += 1;
                if obs.dirty.changed() || obs.uia_changed {
                    changes += 1;
                    println!(
                        "[tick {ticks}] {} dirty tiles, ~{} UIA tokens, changed region {:?}",
                        obs.dirty.changed_count(),
                        obs.uia_tokens,
                        obs.dirty.changed_bounds_pct()
                    );
                }
            }
            Err(e) => println!("[tick] perception unavailable: {e}"),
        }
    }
    os.hotkey().unregister()?;
    Ok(())
}

#[cfg(windows)]
fn voice(dry_run: bool, seconds: u64) -> Result<()> {
    let cfg = Config::load()?;
    let os = OsBackend::new();
    let api_key = std::env::var("GEODUO_STT_API_KEY")
        .ok()
        .or_else(|| std::env::var("GEODUO_API_KEY").ok())
        .or_else(|| std::env::var("OPENAI_API_KEY").ok());
    let model = cfg
        .stt_model
        .clone()
        .unwrap_or_else(|| "whisper-1".to_string());
    let endpoint = cfg.stt_endpoint.clone().unwrap_or_default();
    let asr_cfg = AsrConfig::new(endpoint.clone(), model.clone(), api_key);
    let start = Instant::now();

    if dry_run {
        let mut mic = geoduo_voice::WinMic::new();
        PcmSource::start(&mut mic)?;
        let mut vad = VadSegmenter::new(&asr_cfg);
        let mut partials = 0usize;
        let mut finals = 0usize;
        println!(
            "GeoDUO voice (dry-run local VAD): {} Hz mono PCM16 (Esc×2 to stop)",
            geoduo_voice::PCM_SAMPLE_RATE
        );
        loop {
            if os.hotkey().double_esc(cfg.double_esc_ms) {
                println!("stopped by Esc×2");
                break;
            }
            if seconds > 0 && start.elapsed().as_secs() >= seconds {
                println!("stopped after {seconds}s ({partials} partials, {finals} finals)");
                break;
            }
            let pcm = PcmSource::drain_pcm(&mic, 100)?;
            if pcm.is_empty() {
                continue;
            }
            let rms = pcm16_rms(&pcm);
            match vad.push(&pcm, Instant::now()) {
                VadEvent::Partial(chunk) => {
                    partials += 1;
                    let ms = chunk.len() * 1000 / (geoduo_voice::PCM_SAMPLE_RATE as usize * 2);
                    println!("[partial {partials}] {ms} ms (rms {rms:.0})");
                }
                VadEvent::Final(chunk) => {
                    finals += 1;
                    let ms = chunk.len() * 1000 / (geoduo_voice::PCM_SAMPLE_RATE as usize * 2);
                    let wav_bytes = encode_wav_pcm16(&chunk, geoduo_voice::PCM_SAMPLE_RATE).len();
                    println!("[final {finals}] {ms} ms, {wav_bytes} WAV bytes (rms {rms:.0})");
                }
                VadEvent::None => {}
            }
        }
        let _ = PcmSource::stop(&mut mic);
        return Ok(());
    }

    if endpoint.trim().is_empty() {
        anyhow::bail!(
            "stt_endpoint is not configured in {}; set it to an OpenAI-compatible /audio/transcriptions URL, or run `geoduo voice --dry-run` to test local microphone VAD",
            Config::path()?.display()
        );
    }

    let tts = Arc::new(geoduo_voice::WinSapiTts::new());
    let gate = SafetyGate::new(cfg.clone(), Box::new(CliConfirm { prompt: true }));
    let mut agent = AgentLoop::new(cfg.clone(), gate, ExecutionMode::Live)?.with_tts(tts.clone());
    let interrupt = agent.interrupt_handle();
    let mic = geoduo_voice::WinMic::new();
    let mut asr = WhisperAsr::new(mic, asr_cfg);
    asr.start()?;
    println!("GeoDUO voice (live): stt={endpoint} model={model} (Esc×2 to stop)");

    loop {
        if os.hotkey().double_esc(cfg.double_esc_ms) {
            interrupt.cancel();
            println!("stopped by Esc×2");
            break;
        }
        if seconds > 0 && start.elapsed().as_secs() >= seconds {
            println!("stopped after {seconds}s");
            break;
        }
        while let Some(partial) = asr.poll_partial()? {
            // Full-duplex barge-in: silence any active spoken reply as soon as the user speaks.
            let _ = geoduo_voice::TextToSpeech::stop(tts.as_ref());
            if let Some(steer) = agent.on_voice_partial(&partial) {
                println!("[steer] {steer}");
                if steer.eq_ignore_ascii_case("stop")
                    || steer.to_ascii_lowercase().contains("stop listening")
                {
                    interrupt.cancel();
                }
            }
        }
        while let Some(transcript) = asr.poll_final()? {
            println!("[heard] {transcript}");
            agent.on_voice_final(&transcript);
            match agent.run_streaming(&transcript, ExecutionMode::Live, |a| println!("  -> {a}")) {
                Ok(outcome) => {
                    println!(
                        "[done] {} ({} actions, source {})",
                        outcome.record.outcome,
                        outcome.actions.len(),
                        outcome.source
                    );
                }
                Err(e) => {
                    println!("[error] {e}");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    let _ = asr.stop();
    let _ = geoduo_voice::TextToSpeech::stop(tts.as_ref());
    Ok(())
}

#[cfg(not(windows))]
fn voice(_dry_run: bool, _seconds: u64) -> Result<()> {
    anyhow::bail!("native microphone voice loop is currently implemented on Windows only")
}

fn capture(output: &str) -> Result<()> {
    let cfg = Config::load()?;
    let os = OsBackend::new();
    let mut img = os.capture().capture_screen()?;
    let redacted = if let Ok(windows) = os.windows().list_windows() {
        let mask = geoduo_vision::RedactionMask::from_windows(&windows, &cfg.excluded_apps);
        let count = mask.rects.len();
        mask.apply(&mut img);
        count
    } else {
        0
    };
    img.save(output)?;
    if redacted > 0 {
        println!(
            "saved {}x{} capture to {output} ({redacted} excluded window(s) redacted)",
            img.width(),
            img.height()
        );
    } else {
        println!("saved {}x{} capture to {output}", img.width(), img.height());
    }
    Ok(())
}

fn bench(iterations: usize) -> Result<()> {
    let cfg = Config::load()?;
    let gate = SafetyGate::new(cfg.clone(), Box::new(AutoDeny));
    let os = OsBackend::new();
    let samples = [
        "scroll down",
        "next tab",
        "open calculator",
        "volume 50",
        "stop listening",
    ];

    let mut grammar_ns = Vec::new();
    for i in 0..iterations {
        let req = samples[i % samples.len()];
        let t = Instant::now();
        let actions = parse_instant(req, &cfg);
        grammar_ns.push(t.elapsed().as_micros());
        anyhow::ensure!(actions.is_some(), "bench sample '{req}' did not parse");
    }
    let mut policy_us = Vec::new();
    for _ in 0..iterations {
        let t = Instant::now();
        let _ = gate.authorize(&Action::Scroll { dx: 0, dy: -100 }, "Notepad")?;
        policy_us.push(t.elapsed().as_micros());
    }
    let mut capture_ms = Vec::new();
    for _ in 0..iterations.min(5) {
        let t = Instant::now();
        match os.capture().capture_screen() {
            Ok(_) => capture_ms.push(t.elapsed().as_micros()),
            Err(_) => break,
        }
    }
    let mut observe_us = Vec::new();
    let mut dirty_tiles = 0usize;
    {
        let shared = std::sync::Arc::new(OsBackend::new());
        let mut observer = geoduo_vision::Observer::new(shared, cfg.clone());
        for _ in 0..iterations.min(5) {
            let t = Instant::now();
            match observer.tick() {
                Ok(obs) => {
                    observe_us.push(t.elapsed().as_micros());
                    dirty_tiles = obs.dirty.changed_count();
                }
                Err(_) => break,
            }
        }
    }

    println!("GeoDUO local benchmark ({iterations} iterations)");
    println!(
        "  grammar p50/p95:  {} / {} µs",
        percentile(&mut grammar_ns, 50),
        percentile(&mut grammar_ns, 95)
    );
    println!(
        "  policy  p50/p95:  {} / {} µs",
        percentile(&mut policy_us, 50),
        percentile(&mut policy_us, 95)
    );
    if capture_ms.is_empty() {
        println!("  capture:          unavailable on this machine");
    } else {
        println!(
            "  capture p50/p95:  {} / {} µs",
            percentile(&mut capture_ms, 50),
            percentile(&mut capture_ms, 95)
        );
    }
    if observe_us.is_empty() {
        println!("  observation:      unavailable on this machine");
    } else {
        println!(
            "  observation p50/p95: {} / {} µs (latest dirty tiles: {}/48)",
            percentile(&mut observe_us, 50),
            percentile(&mut observe_us, 95),
            dirty_tiles
        );
    }
    Ok(())
}

fn percentile(values: &mut [u128], p: usize) -> u128 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    let idx = ((values.len() - 1) * p / 100).min(values.len() - 1);
    values[idx]
}

fn replay(output: &str) -> Result<()> {
    let records = TraceStore::read_all(&Config::traces_dir()?)?;
    let mut md = format!(
        "# GeoDUO trace report\n\n{} runs recorded.\n\n",
        records.len()
    );
    for r in &records {
        md.push_str(&format!("## {} — {}\n\n", r.run_id, r.request));
        md.push_str(&format!(
            "- Source: {} | Outcome: {} | Actions: {}\n\n",
            r.source,
            r.outcome,
            r.actions.len()
        ));
        md.push_str("| Span | ms | Detail |\n|---|---:|---|\n");
        for s in &r.spans {
            md.push_str(&format!(
                "| {} | {} | {} |\n",
                s.name,
                s.duration_ms,
                s.detail.as_deref().unwrap_or("")
            ));
        }
        md.push('\n');
    }
    std::fs::write(output, md)?;
    println!("wrote {output} ({} runs)", records.len());
    Ok(())
}

fn undo(list: bool, mode: ExecutionMode) -> Result<()> {
    let cfg = Config::load()?;
    let path = Config::undo_path()?;
    if list {
        let journal = UndoJournal::load(&path, 128)?;
        if journal.is_empty() {
            println!("undo journal is empty");
            return Ok(());
        }
        for (i, entry) in journal.entries().enumerate() {
            let inv = entry
                .inverse
                .as_ref()
                .map(|a| a.caption())
                .unwrap_or_else(|| "none".into());
            println!(
                "{}. [{}] {} (inverse: {})",
                i + 1,
                entry.at.format("%H:%M:%S"),
                entry.action.caption(),
                inv
            );
        }
        return Ok(());
    }
    let gate = SafetyGate::new(
        cfg.clone(),
        Box::new(CliConfirm {
            prompt: matches!(mode, ExecutionMode::Live),
        }),
    );
    let mut agent = AgentLoop::new(cfg, gate, mode)?;
    match agent.undo_last(mode)? {
        Some(caption) => println!(
            "undo ({}): {caption}",
            if mode == ExecutionMode::Live {
                "live"
            } else {
                "dry-run"
            }
        ),
        None => println!("nothing reversible to undo"),
    }
    Ok(())
}

fn macro_compile(name: &str, run_id: Option<&str>) -> Result<()> {
    let records = TraceStore::read_all(&Config::traces_dir()?)?;
    let record = match run_id {
        Some(id) => records
            .iter()
            .find(|r| r.run_id == id || r.run_id.starts_with(id))
            .ok_or_else(|| anyhow::anyhow!("trace '{id}' not found"))?,
        None => records
            .last()
            .ok_or_else(|| anyhow::anyhow!("no recorded traces to compile"))?,
    };
    let macro_def = compile_trace(name, record)?;
    let store = MacroStore::new(Config::macros_dir()?)?;
    let path = store.save(&macro_def)?;
    println!(
        "compiled macro '{}' ({} steps) -> {}",
        macro_def.name,
        macro_def.steps.len(),
        path.display()
    );
    Ok(())
}

fn macro_list() -> Result<()> {
    let store = MacroStore::new(Config::macros_dir()?)?;
    let macros = store.list()?;
    if macros.is_empty() {
        println!("no saved macros in {}", store.dir().display());
        return Ok(());
    }
    for m in macros {
        println!("  {} ({} steps) — {}", m.name, m.steps.len(), m.description);
    }
    Ok(())
}

fn macro_run(name: &str, mode: ExecutionMode, allow_confirm: bool) -> Result<()> {
    let cfg = Config::load()?;
    let store = MacroStore::new(Config::macros_dir()?)?;
    let macro_def = store.load(name)?;
    let confirm: Box<dyn Confirmation> = if allow_confirm {
        Box::new(AutoAllow)
    } else {
        Box::new(CliConfirm {
            prompt: matches!(mode, ExecutionMode::Live),
        })
    };
    let gate = SafetyGate::new(cfg.clone(), confirm);
    let os = OsBackend::new();
    let window = os
        .windows()
        .active_window()
        .map(|w| format!("{} [{}]", w.title, w.class))
        .unwrap_or_else(|_| "<unknown>".into());
    println!(
        "macro '{}' ({} steps, {}):",
        macro_def.name,
        macro_def.steps.len(),
        if mode == ExecutionMode::Live {
            "live"
        } else {
            "dry-run"
        }
    );
    let mut journal = Config::undo_path()
        .ok()
        .and_then(|p| UndoJournal::load(&p, 128).ok())
        .unwrap_or_else(|| UndoJournal::new(128));
    for (i, step) in macro_def.steps.iter().enumerate() {
        let decision = gate.authorize(step, &window)?;
        if let geoduo_safety::Decision::Denied(reason) = decision {
            anyhow::bail!(
                "safety gate denied step '{}' ({}): {reason}",
                i + 1,
                step.caption()
            );
        }
        println!("  {}. {}", i + 1, step.caption());
        if mode == ExecutionMode::Live {
            if matches!(decision, geoduo_safety::Decision::AllowAndRecord) {
                journal.record(step.clone());
            }
            geoduo_agent::execute_os(&os, step)?;
        }
    }
    if mode == ExecutionMode::Live
        && let Ok(path) = Config::undo_path()
    {
        let _ = journal.save(&path);
    }
    Ok(())
}

fn eval_suite(suite: &str, output: Option<&str>) -> Result<()> {
    let tasks: Vec<EvalTask> = if suite == "builtin" {
        builtin_suite()
    } else {
        let bytes = std::fs::read(suite)?;
        serde_json::from_slice(&bytes)?
    };
    let mut cfg = Config::load()?;
    cfg.record_traces = false;
    let mut results = Vec::with_capacity(tasks.len());
    for task in tasks {
        let gate = SafetyGate::new(cfg.clone(), Box::new(AutoDeny));
        let mut agent = AgentLoop::new(cfg.clone(), gate, ExecutionMode::DryRun)?;
        let t = Instant::now();
        let outcome = agent.run(&task.prompt, ExecutionMode::DryRun);
        let latency_ms = t.elapsed().as_millis();
        match outcome {
            Ok(out) => {
                let joined = out.actions.join(" | ").to_ascii_lowercase();
                let actions_ok = task
                    .expected_actions
                    .iter()
                    .all(|needle| joined.contains(&needle.to_ascii_lowercase()));
                let latency_ok = task.max_latency_ms.is_none_or(|max| latency_ms <= max);
                let passed = actions_ok && latency_ok;
                let note = if !actions_ok {
                    Some(format!("missing expected {:?}", task.expected_actions))
                } else if !latency_ok {
                    Some(format!("latency {latency_ms}ms > budget"))
                } else {
                    None
                };
                results.push(EvalResult {
                    task_id: task.id,
                    suite: task.suite,
                    prompt: task.prompt,
                    source: out.source,
                    passed,
                    latency_ms,
                    actions: out.actions,
                    note,
                });
            }
            Err(e) => {
                results.push(EvalResult {
                    task_id: task.id,
                    suite: task.suite,
                    prompt: task.prompt,
                    source: "error".into(),
                    passed: false,
                    latency_ms,
                    actions: Vec::new(),
                    note: Some(e.to_string()),
                });
            }
        }
    }
    let report = EvalReport::from_results(results);
    let md = report.to_markdown();
    if let Some(path) = output {
        std::fs::write(path, &md)?;
        println!("wrote {path}");
    }
    print!("{md}");
    Ok(())
}

fn status() -> Result<()> {
    let cfg = Config::load()?;
    let os = OsBackend::new();
    let active = os
        .windows()
        .active_window()
        .map(|w| format!("{} [{}]", w.title, w.class))
        .unwrap_or_else(|_| "<unavailable>".into());
    let excluded = cfg.is_excluded(&active);
    let provider = active_provider(&cfg)
        .map(|p| p.info().name)
        .unwrap_or_else(|_| "unavailable".into());
    let stt = cfg
        .stt_endpoint
        .as_deref()
        .unwrap_or("unconfigured (use --dry-run)");
    let undo_count = Config::undo_path()
        .ok()
        .and_then(|p| UndoJournal::load(&p, 128).ok())
        .map(|j| j.len())
        .unwrap_or(0);
    let macro_count = Config::macros_dir()
        .ok()
        .and_then(|d| MacroStore::new(d).ok())
        .and_then(|s| s.list().ok())
        .map(|m| m.len())
        .unwrap_or(0);
    let trace_count = Config::traces_dir()
        .ok()
        .and_then(|d| TraceStore::read_all(&d).ok())
        .map(|t| t.len())
        .unwrap_or(0);
    println!("GeoDUO status");
    println!(
        "  window:   {active}{}",
        if excluded { " [EXCLUDED]" } else { "" }
    );
    println!("  hotkey:   {} (Esc×2 {}ms)", cfg.hotkey, cfg.double_esc_ms);
    println!("  provider: {provider}");
    println!("  voice:    {stt}");
    println!("  undo:     {undo_count} entries");
    println!("  macros:   {macro_count} saved");
    println!("  traces:   {trace_count} recorded");
    Ok(())
}
