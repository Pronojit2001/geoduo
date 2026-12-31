# GeoDUO Benchmarks

All numbers below are **locally measured on one machine** with `geoduo bench`, not developer estimates or competitor comparisons. Reproduce with:

```powershell
cargo build --release
.\target\release\geoduo.exe bench 25
.\target\release\geoduo.exe replay bench-report.md
```

## Phase 1 baseline (Windows 11, x86_64, 1920×1080, 2026-12-31)

| Metric | p50 | p95 | Notes |
|---|---:|---:|---|
| Tier 0 instant grammar | 2 µs | 3 µs | Pure Rust, no model, no network |
| Local safety policy | <1 µs | <1 µs | Deterministic risk + exclusion check |
| Full-screen GDI capture | 32.7 ms | 39.7 ms | 1920×1080 RGBA, unoptimized full-frame path |
| Change-gated observation tick | 78.8 ms | 80.6 ms | Capture + redaction + 8×6 tile diff + UIA dump; 2/48 tiles dirty |

Offline demo provider (`run --dry-run "find the blue button"`): first action dispatched at **101 ms**, including the ~79 ms observation tick; no network. Real provider time-to-first-action depends on your endpoint and model and is recorded per run in the JSONL trace spans (`observe`, `provider-stream`, `dispatch`).

Release binary: **5.18 MB** (`geoduo.exe`, stripped symbols).

## Not yet measured (Phase 1+ / Phase 2)

- Model-mediated time-to-first-action across real providers (BYOK/BYOS).
- Continuous background capture loop throughput vs single-tick observation.
- UIA dump latency and token count across app families.
- Stop/barge-in latency under live audio.
- Task pass rate on OSWorld / Realtime-Bench adapters.

Until those are published with reproducible commands, GeoDUO makes **no latency or accuracy superiority claims** over ChatGPT Skydive or any alternative; the field's published `<6 ms`, `42 ms`, `17×`, and `26×` figures are developer claims measured under different setups.
