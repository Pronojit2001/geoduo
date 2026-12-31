<p align="center">
  <img src="assets/logo.jpg" alt="GeoDUO logo" width="420" />
</p>

# GeoDUO

<p align="center">
  <a href="https://github.com/Pronojit2001/geoduo/releases"><img src="https://img.shields.io/github/v/release/Pronojit2001/geoduo?color=7AA761&label=release" alt="Latest release" /></a>
  <a href="https://github.com/Pronojit2001/geoduo/actions/workflows/ci.yml"><img src="https://github.com/Pronojit2001/geoduo/actions/workflows/ci.yml/badge.svg" alt="CI (Windows)" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-142B54" alt="MIT License" /></a>
</p>

**Open-source, cross-platform, real-time voice and screen desktop agent written in Rust.**
Talk or type, watch every move, change your mind mid-task — no subscription, no vendor lock-in.

GeoDUO combines the five proven patterns of modern computer-use agents in one small native Rust workspace:

1. **Change-gated continuous perception** — dirty-region screen deltas + native accessibility trees, not screenshot-turn ping-pong.
2. **Dual-brain routing** — Tier 0 local Rust grammar (<15 ms) → Tier 0.5 small local reflex → Tier 1 zero-think fast cloud → Tier 2 deep planner.
3. **Line-by-line streaming execution** — one atomic action per line, dispatched as it arrives.
4. **Hard local safety gates** — deterministic risk classification outside the model, un-bypassable local Confirm, app exclusions, undo journal.
5. **Human always wins** — Esc×2, physical mouse/keyboard takeover, assistive-pointer tolerance, instant Stop.

| | GeoDUO | ChatGPT Skydive |
|---|---|---|
| License | MIT, auditable | Proprietary |
| Price | Free; bring your own plan, key, or local model | ChatGPT Pro / Business Premium + weekly caps |
| Platforms | Windows first; macOS & Linux planned | ChatGPT desktop app (macOS, Windows); no Linux |
| Models | Codex/Claude/OpenAI-compatible/Ollama/local | OpenAI only |
| Data | Local policy daemon, app exclusions, redacted observation context, zero telemetry | Cloud stream, vendor retention policy |

> Honest note: Skydive's sub-second reaction times come from OpenAI's custom realtime inference stack. GeoDUO wins through local fast paths, no-think locks, freedom of model/OS, privacy and zero extra subscription — and publishes reproducible benchmarks instead of unverifiable speed claims.

## Status — Windows complete (Phases 1–3 core)

Working now:

- `geoduo doctor` / `geoduo self-check` / `geoduo status` — offline readiness diagnostics (including local Ollama / LM Studio / Whisper port detection) and compact HUD status snapshot.
- `geoduo hud` — native Win32 always-on-top floating HUD pill styled in GeoDUO navy/sage colors (click, Esc, or `--seconds` to dismiss).
- `geoduo mcp` — lightweight stdio JSON-RPC 2.0 MCP server exposing `geoduo_status`, `geoduo_grammar`, `geoduo_observe`, `geoduo_run` (dry-run default), `geoduo_undo`, and `geoduo_eval`.
- `geoduo grammar` — Tier 0 zero-LLM instant command parser (open apps/URLs, scroll, tab control, volume, click, type, press keys, stop, hide/show HUD).
- `geoduo observe` — one change-gated observation: 48-tile dirty screen mask, redaction of excluded windows, and compact UIA delta with `#id` controls.
- `geoduo daemon` — continuous change-gated perception loop with global talk hotkey (`alt+shift+space`), Esc×2 human takeover, and interactive command entry on hotkey.
- `geoduo voice` — full-duplex Windows voice loop: `--dry-run` local 16 kHz PCM VAD segmentation (`WinMic`), or live streaming Whisper-compatible ASR (`WhisperAsr`) + offline SAPI TTS (`WinSapiTts`) + mid-flight steering.
- `geoduo run` — Tier 0 instant grammar → Tier 0.5 deterministic UIA reflex (`match_reflex`) → configured OpenAI-compatible provider streamed line-by-line through the single local `SafetyGate` and shared `InputArbiter`; `--dry-run`, `--live`, and `--allow-confirm` modes.
- `geoduo undo` — inspect (`--list`) or execute (`--dry-run` / `--live`) rollback of the latest reversible action from the persistent undo journal (`%APPDATA%\GeoDUO\undo.jsonl`).
- `geoduo macro` — `compile`, `list`, and `run` reusable macros compiled from recorded JSONL traces (`%APPDATA%\GeoDUO\macros\`); every step still passes `SafetyGate`.
- `geoduo eval` — reproducible Realtime-Bench / OSWorld-style evaluation harness (`--suite builtin` or custom JSON task file) with Markdown report export.
- `geoduo uia-dump` — compact Windows UI Automation tree with short `#id` references and token estimate.
- `geoduo capture` — native screen capture to PNG (Windows GDI).
- `geoduo bench` / `geoduo replay` — local timing harness (grammar, policy, capture, observation) + Markdown trace export.
- Persistent config in `%APPDATA%\GeoDUO\config.json`, lossless JSONL trace store, hot-swappable `SteeringHub` for mid-task corrections.

Configure `provider_endpoint` and `provider_model` in `%APPDATA%\GeoDUO\config.json` (plus `GEODUO_API_KEY` or `OPENAI_API_KEY`) to use a real model, and `stt_endpoint` / `stt_model` (plus `GEODUO_STT_API_KEY`) for live voice transcription; without them GeoDUO runs the offline `demo` provider and local VAD `--dry-run`.

## Quick start (Windows)

```powershell
cargo build --release
.\target\release\geoduo.exe self-check
.\target\release\geoduo.exe doctor
.\target\release\geoduo.exe status
.\target\release\geoduo.exe eval --suite builtin
.\target\release\geoduo.exe observe
.\target\release\geoduo.exe daemon --seconds 5
.\target\release\geoduo.exe voice --dry-run --seconds 5
.\target\release\geoduo.exe run --dry-run "scroll down"
.\target\release\geoduo.exe run --dry-run "find the blue button"
.\target\release\geoduo.exe undo --list
.\target\release\geoduo.exe macro list
.\target\release\geoduo.exe uia-dump
```

## Workspace crates

| Crate | Purpose |
|---|---|
| `geoduo-core` | Shared types, config, instant grammar, steering hub, trace store |
| `geoduo-safety` | Local policy daemon, deterministic risk classifier, Confirm gate, undo journal |
| `geoduo-os` | Native OS backends: capture, input, accessibility DOM, window discovery, global hotkey + Esc×2 |
| `geoduo-vision` | 48-tile dirty regions, excluded-window redaction, bounded observation ring |
| `geoduo-voice` | Streaming ASR/TTS interfaces and partial-transcript steerer |
| `geoduo-providers` | BYOS + OpenAI-compatible SSE streaming provider layer, offline demo provider |
| `geoduo-agent` | Tier router, line-by-line streaming executor, interruption handling |
| `geoduo-cli` | `geoduo` binary: doctor, observe, daemon, run, uia-dump, capture, bench, replay |

See [ARCHITECTURE.md](ARCHITECTURE.md) for the design, [SECURITY.md](SECURITY.md) for the exact data boundary, and [BENCHMARKS.md](BENCHMARKS.md) for measured numbers.

## Roadmap

- **Phase 1 (in progress)** — change-gated observation ring, live provider streaming, Windows UIA invocation, global hotkey + Esc×2 human takeover, and the continuous perception daemon are done; remaining: macOS AX + ScreenCaptureKit and Linux AT-SPI + X11/PipeWire.
- **Phase 2** — full-duplex voice + local TTS on all OSes, small offline reflex/grounding bundle, undo journal UX, parallel per-app agents with shared input arbiter.
- **Phase 3** — trace→macro compiler, `Realtime-Bench`/`OSWorld` adapters, signed + SBOM + attested releases, HUD/tray/settings app.

## Install & Releases (Windows x86_64)

Download prebuilt binaries (`geoduo.exe`, `geoduo-v*-windows-x86_64.zip`, `SHA256SUMS.txt`, and `SECURITY-MANIFEST.json`) from [GitHub Releases](https://github.com/Pronojit2001/geoduo/releases), or install via PowerShell with automatic SHA-256 verification:

```powershell
irm https://raw.githubusercontent.com/Pronojit2001/geoduo/main/install.ps1 | iex
```

## Contributors

Maintained by [@Pronojit2001](https://github.com/Pronojit2001). See [CONTRIBUTORS.md](CONTRIBUTORS.md) and the [GitHub Contributors graph](https://github.com/Pronojit2001/geoduo/graphs/contributors).

## License

MIT — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
