# Security & Data Boundary

GeoDUO's safety policy runs **locally, outside the model**, and a model cannot approve its own actions or disable the Confirm gate.

## What leaves your computer (Phase 1)

| Command | Network | Destination |
|---|---|---|
| `self-check`, `doctor`, `grammar`, `observe`, `daemon` perception ticks, `uia-dump`, `capture`, `bench`, `replay` | None | — |
| `run` with an instant local command, or `daemon` hotkey with an instant command | None | — |
| `run` with a model request, or `daemon` hotkey with a model request | Configured provider only | Endpoint you choose |

A model request sends your request text plus a compact text observation (dirty-region percentages and the redacted UIA tree). **Raw screen pixels are never transmitted.** Observed frames and excluded-window rectangles are computed and redacted locally.

GeoDUO has **no telemetry, no analytics, no crash uploader, and no auto-update**.

## Hard rules

- **Confirm required** for irreversible actions: sending messages/emails, purchases/payments, deletion, credential entry, signing, installing software, quitting apps.
- **Password and secure fields are never read by the accessibility tree** (UIA never reads secure edit controls).
- **App exclusions** block control and UIA inspection of configured sensitive windows, and both the observation pipeline and `geoduo capture` black out their rectangles locally with `RedactionMask`.
- Machine-readable data-flow manifest: [SECURITY-MANIFEST.json](SECURITY-MANIFEST.json).
- **Undo journal** records reversible actions (scroll, tab switch, focus) so they can be rolled back where the OS supports it.
- **Human takeover** — Esc×2 (`double_esc_ms` window) or deliberate physical input stops the run and releases held keys; the global hotkey registers on the daemon thread only.
- **Dry-run** is the default for `run` unless `--live` is passed.

## Reporting vulnerabilities

Please report privately via GitHub Security Advisories on the GeoDUO repository before public disclosure.
