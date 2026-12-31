//! Lightweight stdio JSON-RPC 2.0 MCP server (`geoduo mcp`).
//!
//! Lets coding agents (Claude Code, Codex, etc.) call GeoDUO through the same
//! local `SafetyGate`. `geoduo_run` defaults to dry-run unless explicitly passed
//! `"live": true`.

use anyhow::Result;
use geoduo_agent::{AgentLoop, ExecutionMode};
use geoduo_core::{Config, EvalReport, EvalResult, builtin_suite, grammar::parse_instant};
use geoduo_os::OsBackend;
use geoduo_safety::{AutoDeny, SafetyGate, UndoJournal};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Instant;

pub fn serve() -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                write_json(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("parse error: {e}") }
                    }),
                )?;
                continue;
            }
        };
        let id = req.get("id").cloned();
        let method = req["method"].as_str().unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let Some(id) = id else {
            // Notification (no response expected).
            continue;
        };
        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "geoduo", "version": env!("CARGO_PKG_VERSION") }
                }
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_specs() }
            }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match call_tool(name, &args) {
                    Ok(text) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "content": [{ "type": "text", "text": text }] }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "isError": true,
                            "content": [{ "type": "text", "text": e.to_string() }]
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            }),
        };
        write_json(&mut stdout, &response)?;
    }
    Ok(())
}

fn write_json(out: &mut impl Write, v: &Value) -> Result<()> {
    serde_json::to_writer(&mut *out, v)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn tool_specs() -> Value {
    json!([
        {
            "name": "geoduo_status",
            "description": "Return active window, exclusion state, hotkey, undo depth, and config summary.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "geoduo_grammar",
            "description": "Parse a request through Tier 0 local instant grammar (no model call).",
            "inputSchema": {
                "type": "object",
                "properties": { "request": { "type": "string" } },
                "required": ["request"]
            }
        },
        {
            "name": "geoduo_observe",
            "description": "Capture one change-gated screen + redacted UIA observation.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "geoduo_run",
            "description": "Run a desktop request through Tier 0 grammar, Tier 0.5 reflex, or the configured provider behind SafetyGate (dry-run by default).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "live": { "type": "boolean", "default": false }
                },
                "required": ["request"]
            }
        },
        {
            "name": "geoduo_undo",
            "description": "Inspect the undo journal or roll back the latest reversible action (dry-run by default).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "list": { "type": "boolean", "default": true },
                    "live": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "geoduo_eval",
            "description": "Run the built-in Realtime-Bench / OSWorld smoke suite and return Markdown results.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Result<String> {
    let cfg = Config::load()?;
    match name {
        "geoduo_status" => {
            let os = OsBackend::new();
            let active = os
                .windows()
                .active_window()
                .map(|w| format!("{} [{}]", w.title, w.class))
                .unwrap_or_else(|_| "<unavailable>".into());
            let undo_len = Config::undo_path()
                .ok()
                .and_then(|p| UndoJournal::load(&p, 128).ok())
                .map(|j| j.len())
                .unwrap_or(0);
            Ok(format!(
                "window: {active}\nexcluded: {}\nhotkey: {}\nundo_entries: {undo_len}",
                cfg.is_excluded(&active),
                cfg.hotkey
            ))
        }
        "geoduo_grammar" => {
            let request = args["request"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("missing request"))?;
            match parse_instant(request, &cfg) {
                Some(actions) => Ok(actions
                    .iter()
                    .map(|a| a.caption())
                    .collect::<Vec<_>>()
                    .join("\n")),
                None => Ok("no instant match".into()),
            }
        }
        "geoduo_observe" => {
            let os = std::sync::Arc::new(OsBackend::new());
            geoduo_agent::observe_once(&os, &cfg)
        }
        "geoduo_run" => {
            let request = args["request"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("missing request"))?;
            let mode = if args["live"].as_bool().unwrap_or(false) {
                ExecutionMode::Live
            } else {
                ExecutionMode::DryRun
            };
            let gate = SafetyGate::new(cfg.clone(), Box::new(AutoDeny));
            let mut agent = AgentLoop::new(cfg, gate, mode)?;
            let outcome = agent.run(request, mode)?;
            Ok(format!(
                "source: {}\noutcome: {}\nactions:\n{}",
                outcome.source,
                outcome.record.outcome,
                outcome.actions.join("\n")
            ))
        }
        "geoduo_undo" => {
            let list = args["list"].as_bool().unwrap_or(true);
            let mode = if args["live"].as_bool().unwrap_or(false) {
                ExecutionMode::Live
            } else {
                ExecutionMode::DryRun
            };
            if list {
                let journal = UndoJournal::load(&Config::undo_path()?, 128)?;
                let lines: Vec<String> = journal.entries().map(|e| e.action.caption()).collect();
                return Ok(if lines.is_empty() {
                    "undo journal is empty".into()
                } else {
                    lines.join("\n")
                });
            }
            let gate = SafetyGate::new(cfg.clone(), Box::new(AutoDeny));
            let mut agent = AgentLoop::new(cfg, gate, mode)?;
            Ok(agent
                .undo_last(mode)?
                .unwrap_or_else(|| "nothing reversible to undo".into()))
        }
        "geoduo_eval" => {
            let mut eval_cfg = cfg;
            eval_cfg.record_traces = false;
            let mut results = Vec::new();
            for task in builtin_suite() {
                let gate = SafetyGate::new(eval_cfg.clone(), Box::new(AutoDeny));
                let mut agent = AgentLoop::new(eval_cfg.clone(), gate, ExecutionMode::DryRun)?;
                let t = Instant::now();
                let out = agent.run(&task.prompt, ExecutionMode::DryRun)?;
                let latency_ms = t.elapsed().as_millis();
                let joined = out.actions.join(" | ").to_ascii_lowercase();
                let actions_ok = task
                    .expected_actions
                    .iter()
                    .all(|n| joined.contains(&n.to_ascii_lowercase()));
                let latency_ok = task.max_latency_ms.is_none_or(|m| latency_ms <= m);
                results.push(EvalResult {
                    task_id: task.id,
                    suite: task.suite,
                    prompt: task.prompt,
                    source: out.source,
                    passed: actions_ok && latency_ok,
                    latency_ms,
                    actions: out.actions,
                    note: None,
                });
            }
            Ok(EvalReport::from_results(results).to_markdown())
        }
        other => anyhow::bail!("unknown tool: {other}"),
    }
}
