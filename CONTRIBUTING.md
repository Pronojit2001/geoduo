# Contributing to GeoDUO

GeoDUO is MIT-licensed and clean-room: please do not copy code from other computer-use projects. Architecture ideas are documented in [NOTICE](NOTICE).

## Development

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
.\target\release\geoduo.exe self-check
.\target\release\geoduo.exe doctor
```

CI runs formatting, clippy, tests, and a release build on Windows, macOS, and Linux. Non-Windows builds currently compile with explicit "Phase 1" errors for OS backends; adding a macOS (`objc2`) or Linux (`AT-SPI`/X11/PipeWire) backend behind `#[cfg]` is a high-impact contribution.

## Rules for changes

1. Every action from every source must pass through `geoduo_safety::SafetyGate`.
2. Never allow a model or MCP client to disable Confirm or modify `excluded_apps`.
3. Keep `geoduo-core` free of OS and network dependencies.
4. Add unit tests for new grammar rules, risk classifications, and parsers.
5. Update [SECURITY.md](SECURITY.md) whenever data leaving the machine changes.
6. Do not publish unverified latency numbers; extend [BENCHMARKS.md](BENCHMARKS.md) with reproducible commands.

## Reporting vulnerabilities

Use GitHub Security Advisories (private) before public disclosure.
