# GeoDUO Architecture

## Design principles

1. **Local first, model second.** Anything deterministic (scroll, tab control, launching apps, stop, safety classification) never waits for a network round-trip.
2. **One execution gate.** Every proposed action — from local grammar, a streaming model, MCP, or a queued macro — passes through the same `SafetyGate` before touching the OS.
3. **Separate policy from intelligence.** The safety policy daemon lives outside the model and cannot be approved or disabled by it.
4. **Human input has absolute priority.** The global talk hotkey (`alt+shift+space`), Esc×2 (`GetAsyncKeyState` edge detection within `double_esc_ms`), Stop, and deliberate physical input preempt the agent and release held keys immediately.
5. **Observable by default.** Every run writes structured JSONL with wall-clock spans for perception, policy, inference, dispatch, and verification.

## Tier router

```
utterance / typed request
        │
        ▼
┌───────────────────────────┐
│ Tier 0: Instant grammar   │  Rust rules, 0 model calls, ~0–15 ms
│ (geoduo-core::grammar)    │
└─────────────┬─────────────┘
              │ miss
              ▼
┌───────────────────────────┐
│ SafetyGate (Tier 0.5)     │  deterministic risk + Confirm + undo ledger
│ (geoduo-safety)           │
└─────────────┬─────────────┘
              │ allow
              ▼
┌───────────────────────────┐
│ Tier 1: Fast reflex       │  local small model / zero-think BYOK  [Phase 2]
│ Tier 2: Deep planner      │  streaming provider + line-by-line actions [Phase 1]
└───────────────────────────┘
```

## Crate boundaries

- `geoduo-core` — no OS or network dependencies; pure types, config, grammar, steering, tracing.
- `geoduo-safety` — depends on core; pure policy + undo journal; testable without a desktop.
- `geoduo-os` — platform-specific `#[cfg]` implementations of `ScreenCapture`, `InputDriver`, `Accessibility`, `WindowDiscovery`, and `Hotkey` (global `RegisterHotKey` + Esc×2 detection on Windows). Non-Windows builds expose the same API with explicit unsupported errors until their backends land.
- `geoduo-vision` — change-gated perception: 8×6 dirty-tile diffing, `RedactionMask` for excluded windows, and a bounded `ObservationRing` pairing visual deltas with compact UIA deltas. Raw pixels never leave the process; provider context contains geometry + accessibility text only.
- `geoduo-voice` — audio/transcript types and `Steerer` (partial transcript merging, mid-flight corrections). Native ASR/TTS backends plug in behind traits.
- `geoduo-providers` — `Provider::stream_text` yields token deltas (SSE for `OpenAiCompatible`), plus `DemoProvider` for offline verification.
- `geoduo-agent` — ties core + safety + vision + os + providers into `AgentLoop`, takes one change-gated observation on a model miss, dispatches completed action lines immediately through the single safety gate, and records wall-clock spans including time-to-first-action.
- `geoduo-cli` — clap binary and human-readable output, including the `daemon` continuous perception + hotkey loop.

## Streaming action line format

One atomic action per line, executed as soon as the line is complete:

```
click 420 310
type "hello world"
press ctrl+shift+tab
invoke #12
wait 250
done "finished"
```

Each line is validated, risk-classified, and (if reversible) recorded in the undo journal before dispatch. A malformed or unsafe line never reaches `geoduo-os`.

## Measurement

`geoduo bench` measures local perception, grammar, policy, and stop latency; `geoduo replay <trace.jsonl>` prints p50/p95 spans. Model-mediated time-to-first-action is measured the same way so claims stay comparable across machines.
