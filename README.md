<p align="center">
  <img src="assets/logo.jpg" alt="GeoDUO by Geodemia" width="460" />
</p>

<h3 align="center">Ultra-fast, open-source real-time voice and screen desktop AI agent built in Rust for Windows.</h3>
<p align="center">
  <strong>Talk while it works. Change your mind mid-task. Zero extra subscription.</strong><br/>
  Made by <a href="https://geodemia.com"><strong>Geodemia</strong></a>
</p>

<p align="center">
  <a href="https://github.com/Pronojit2001/geoduo/releases"><img src="https://img.shields.io/github/v/release/Pronojit2001/geoduo?color=7AA761&label=release" alt="Latest release" /></a>
  <a href="https://github.com/Pronojit2001/geoduo/actions/workflows/ci.yml"><img src="https://github.com/Pronojit2001/geoduo/actions/workflows/ci.yml/badge.svg" alt="CI (Windows)" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-142B54" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%20x86__64-0078D4" alt="Platform Windows x86_64" />
  <img src="https://img.shields.io/badge/built%20with-Rust-B7410E" alt="Built with Rust" />
  <a href="https://geodemia.com"><img src="https://img.shields.io/badge/by-Geodemia-7AA761" alt="Made by Geodemia" /></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#why-geoduo">Why GeoDUO</a> ·
  <a href="#commands">Commands</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="ARCHITECTURE.md">Architecture</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="BENCHMARKS.md">Benchmarks</a> ·
  <a href="CONTRIBUTORS.md">Contributors</a>
</p>

---

<p align="center">
  <img src="assets/demo.gif" alt="GeoDUO animated demo" width="760" />
</p>

GeoDUO combines the five proven patterns of modern computer-use agents into one small, auditable native Rust binary for Windows:

1. **Change-gated continuous perception** — 48-tile dirty-region screen deltas + native Windows UI Automation trees with `#id` handles, not screenshot-turn ping-pong.
2. **Multi-tier routing** — Tier 0 local Rust grammar (`<1 ms`) → Tier 0.5 deterministic UIA reflex (`match_reflex`) → streaming OpenAI-compatible provider with `no_think` preset and automatic failover.
3. **Line-by-line streaming execution** — one atomic action per line, dispatched the instant each line arrives.
4. **Hard local safety gates** — deterministic risk classifier outside the model, un-bypassable local Confirm, excluded-app visual redaction, persistent undo journal.
5. **Human always wins** — `Esc×2` global preemption, assistive-pointer-aware tremor tolerance, instant voice barge-in, shared `InputArbiter` for parallel per-app agents.

## Why GeoDUO

| | GeoDUO (by Geodemia) | ChatGPT Skydive |
|---|---|---|
| **License** | MIT, fully auditable | Proprietary |
| **Price** | Free — bring your own plan, API key, or local model | ChatGPT Pro / Business Premium + weekly caps |
| **Models** | OpenAI-compatible, Ollama, LM Studio, vLLM, OpenRouter, custom + failover | OpenAI only |
| **Voice** | Full-duplex `WinMic` + Whisper-compatible ASR + offline SAPI TTS + barge-in | Vendor cloud voice |
| **Safety** | Local policy daemon, visual redaction, persistent undo journal, zero telemetry | Cloud stream, vendor retention policy |
| **Integrations** | Built-in stdio MCP server (`geoduo mcp`), macros, eval harness | Closed desktop app |

> **Honest note:** Skydive's raw cloud reaction times come from OpenAI's custom realtime inference stack. GeoDUO wins through local fast paths, `no_think` locks, privacy, model freedom, and zero extra subscription — and ships reproducible local benchmarks (`geoduo bench` / `geoduo eval`) instead of unverifiable speed claims.

## Install

### One-line PowerShell installer (Windows x86_64)

Downloads the latest [GitHub Release](https://github.com/Pronojit2001/geoduo/releases), verifies its SHA-256 checksum against `SHA256SUMS.txt`, installs `geoduo.exe` to `%LOCALAPPDATA%\Programs\GeoDUO`, and adds it to your User `PATH`:

```powershell
irm https://raw.githubusercontent.com/Pronojit2001/geoduo/main/install.ps1 | iex
```

### WinGet manifest

A WinGet 1.6 package manifest is included at [packaging/winget/Geodemia.GeoDUO](packaging/winget/Geodemia.GeoDUO) (ready for submission to `microsoft/winget-pkgs` for `winget install Geodemia.GeoDUO`).

### Manual download

Grab `geoduo.exe` or `geoduo-v*-windows-x86_64.zip` along with `SHA256SUMS.txt` and `SECURITY-MANIFEST.json` from [Releases](https://github.com/Pronojit2001/geoduo/releases).

### Build from source (Windows)

```powershell
git clone https://github.com/Pronojit2001/geoduo.git
cd geoduo
cargo build --release
```

Requires Rust stable (`msvc` toolchain) and Visual Studio Build Tools 2022 (`rc.exe` embeds the multi-size `assets/geoduo.ico` and version metadata automatically).

## Quick Start

```powershell
geoduo self-check                       # offline core check (grammar, safety, exclusions)
geoduo doctor                           # diagnostics + local Ollama/LM Studio/Whisper detection
geoduo status                           # compact HUD state snapshot
geoduo hud --seconds 5                  # native Win32 floating HUD pill (navy & sage)
geoduo eval --suite builtin             # Realtime-Bench / OSWorld-style smoke suite
geoduo observe                          # single change-gated observation tick
geoduo daemon --seconds 10              # continuous perception + alt+shift+space hotkey
geoduo voice --dry-run --seconds 5      # local 16 kHz PCM VAD microphone test
geoduo run --dry-run "scroll down"      # Tier 0 instant grammar
geoduo run --dry-run "find the button"  # streaming provider path (offline demo by default)
geoduo undo --list                      # inspect persistent undo journal
geoduo macro list                       # list compiled reusable macros
```

## Commands

| Command | Description |
|---|---|
| `self-check` | Offline check of instant grammar, safety gate, and app exclusions |
| `doctor` | Machine diagnostics + auto-detection of local Ollama (`11434`), LM Studio (`1234`), and Whisper (`8080`) |
| `status` | Concise HUD snapshot (active window, exclusions, hotkey, provider, voice, undo, macros, traces) |
| `app` | Native Windows desktop app window (default when double-clicking `geoduo.exe` or running with no args) |
| `hud` | Always-on-top native Win32 floating HUD pill with animated Skydive-style moving GeoDUO emblem |
| `tray` | Native Windows system tray icon (`geoduo.ico`) with HUD launcher, Settings (`config.json`), Confirm dialog test, and Exit |
| `voice-setup` | Check, download, and configure a local offline `whisper.cpp` sidecar (`--model base.en`, `--download`, `--check`) |
| `grammar "<text>"` | Show Tier 0 zero-LLM actions parsed without any network call |
| `observe` | Capture one 48-tile dirty-region diff + redacted Windows UIA delta |
| `daemon` | Continuous change-gated perception loop with global talk hotkey (`alt+shift+space`) and `Esc×2` stop |
| `voice` | Full-duplex voice loop (`--dry-run` local VAD or live Whisper-compatible ASR + SAPI TTS + barge-in) |
| `run` | Tier 0 → Tier 0.5 reflex → streaming provider (`--dry-run` default, `--live`, `--allow-confirm`) |
| `undo` | Inspect (`--list`) or roll back (`--dry-run` / `--live`) the latest reversible action |
| `macro` | `compile`, `list`, or `run` deterministic macros from recorded JSONL traces |
| `eval` | Run built-in or custom JSON Realtime-Bench / OSWorld-style suites and export Markdown |
| `bench` / `replay` | Local timing harness (grammar, policy, capture, observation) + Markdown trace export |
| `mcp` | Stdio JSON-RPC 2.0 MCP server (`geoduo_status`, `geoduo_grammar`, `geoduo_observe`, `geoduo_run`, `geoduo_undo`, `geoduo_eval`) |
| `uia-dump` | Dump active window's compact Windows UI Automation tree with `#id` handles |
| `capture` | Native GDI screen capture to PNG with local excluded-window redaction |

## Configuration

Stored at `%APPDATA%\GeoDUO\config.json` (all optional fields default cleanly):

```json
{
  "hotkey": "alt+shift+space",
  "double_esc_ms": 900,
  "excluded_apps": ["1password", "bitwarden", "keepass", "dashlane", "lastpass"],
  "confirm_irreversible": true,
  "confirm_every_action": false,
  "show_hud": true,
  "record_traces": true,
  "provider_endpoint": "http://127.0.0.1:11434/v1/chat/completions",
  "provider_model": "qwen2.5:7b",
  "fallback_endpoint": null,
  "fallback_model": null,
  "no_think": true,
  "max_provider_calls": null,
  "stt_endpoint": "http://127.0.0.1:8080/v1/audio/transcriptions",
  "stt_model": "whisper-1",
  "assistive_pointer_radius_px": 12
}
```

Set API keys via environment variables: `GEODUO_API_KEY` (or `OPENAI_API_KEY`), `GEODUO_FALLBACK_API_KEY`, and `GEODUO_STT_API_KEY`. Without a configured provider endpoint, GeoDUO runs its offline `demo` provider.

## Workspace Crates

| Crate | Responsibility |
|---|---|
| `geoduo-core` | Shared `Action` IR, `Config`, Tier 0 grammar, `SteeringHub`, lossless JSONL traces, `MacroStore`, eval adapters |
| `geoduo-safety` | Local `SafetyGate`, deterministic risk classifier, Confirm trait, persistent `UndoJournal` |
| `geoduo-os` | Native Windows backends: GDI capture, SendInput, UIA tree/invoke, window discovery, global hotkey + `Esc×2` |
| `geoduo-vision` | 48-tile dirty-region diffing, `RedactionMask` blackout, bounded `ObservationRing` |
| `geoduo-voice` | `WinMic` 16 kHz PCM capture, local VAD segmenter, chunked Whisper ASR, offline `WinSapiTts`, partial steerer |
| `geoduo-providers` | OpenAI-compatible SSE streaming, `no_think` preset, `FailoverProvider`, per-session call caps, offline `DemoProvider` |
| `geoduo-agent` | `AgentLoop`, Tier 0.5 `match_reflex`, `InputArbiter`, `TakeoverDetector`, `WatcherGuard`, line-by-line executor |
| `geoduo-cli` | `geoduo` binary, native Win32 HUD, stdio MCP server, embedded icon & version metadata |

## Security & Privacy

- **Zero telemetry, zero analytics, zero crash uploader, zero auto-update.**
- **Raw screen pixels never leave your machine** — only geometry + redacted accessibility text go to your chosen provider endpoint.
- Excluded sensitive windows are blocked from UIA inspection and blacked out locally in both `observe` and `capture`.
- See [SECURITY.md](SECURITY.md) and the machine-readable [SECURITY-MANIFEST.json](SECURITY-MANIFEST.json).

## Contributors

Maintained by [@Pronojit2001](https://github.com/Pronojit2001) at **Geodemia**. See [CONTRIBUTORS.md](CONTRIBUTORS.md), [CONTRIBUTING.md](CONTRIBUTING.md), and the [GitHub Contributors graph](https://github.com/Pronojit2001/geoduo/graphs/contributors).

## License

MIT — see [LICENSE](LICENSE) and [NOTICE](NOTICE).

---

<p align="center">
  <a href="https://geodemia.com">
    <img src="assets/geodemia-logo.png" alt="Geodemia" width="140" />
  </a><br/>
  <sub>Built with care by <a href="https://geodemia.com"><strong>Geodemia</strong></a> · Open Source (MIT)</sub>
</p>
