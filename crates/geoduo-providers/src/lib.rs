//! BYOS / BYOK provider layer with true token-delta streaming.
//!
//! `Provider::stream_text` yields text as it arrives (HTTP SSE for
//! OpenAI-compatible endpoints). `geoduo-agent` dispatches each completed action
//! line immediately, without waiting for the full model response.

pub mod discovery;
pub use discovery::{CliProvider, DiscoveredItem, discover_all};

use anyhow::{Context, Result};
use futures::{Stream, StreamExt};
use geoduo_core::{Action, Config};
use serde::{Deserialize, Serialize};
use std::pin::Pin;

pub const ACTION_SYSTEM_PROMPT: &str = "\
You are GeoDUO, a real-time multi-step desktop computer-use agent for Windows.
You run in a closed observe → act → settle loop until you emit `done \"summary\"`.
Emit 1-3 atomic actions per turn (ONE per line, no prose, no markdown fences):
click X Y | double X Y | right X Y | drag X1 Y1 X2 Y2 | scroll DX DY
type \"text\" | press combo | hold combo | release combo | invoke #ID
wait MS | open TARGET | next_tab | prev_tab | close_tab | volume PERCENT
say \"short spoken reply\" | label \"short HUD caption\" | done \"summary\"
Prefer `invoke #ID` when a control has an #id in the UIA tree.
Do NOT emit `done` until the screen actually shows the goal is complete.
Never emit destructive actions (send, pay, delete, install) without confirmation.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub name: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub api_key_present: bool,
}

type TextStream<'a> = Pin<Box<dyn Stream<Item = Result<String>> + Send + 'a>>;
type ActionsFuture<'a> =
    Pin<Box<dyn std::future::Future<Output = Result<Vec<Action>>> + Send + 'a>>;

/// A model backend that yields text deltas as they are generated.
pub trait Provider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    fn stream_text(&self, request: &str, context: &str) -> TextStream<'_>;

    /// Convenience collector for callers that want all actions at once.
    fn stream_actions(&self, request: &str, context: &str) -> ActionsFuture<'_> {
        let request = request.to_string();
        let context = context.to_string();
        Box::pin(async move {
            let stream = self.stream_text(&request, &context);
            futures::pin_mut!(stream);
            let mut full = String::new();
            while let Some(chunk) = stream.next().await {
                full.push_str(&chunk?);
            }
            parse_action_lines(&full)
        })
    }
}

/// Offline provider for deterministic tests and doctor checks. It deliberately
/// splits action lines across chunks to exercise line-by-line streaming.
pub struct DemoProvider;

impl Provider for DemoProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            name: "demo".into(),
            endpoint: None,
            model: None,
            api_key_present: false,
        }
    }

    fn stream_text(&self, request: &str, _context: &str) -> TextStream<'_> {
        let parts = vec![
            "label \"demo: ".to_string(),
            request.replace('"', "'"),
            "\"\n".to_string(),
            "done \"demo\"\n".to_string(),
        ];
        Box::pin(futures::stream::iter(parts.into_iter().map(Ok)))
    }
}

/// OpenAI-compatible chat completions client (works with OpenAI, Ollama,
/// LM Studio, OpenRouter, vLLM, and local gateways).
pub struct OpenAiCompatible {
    endpoint: String,
    model: String,
    api_key: Option<String>,
    no_think: bool,
    client: reqwest::Client,
}

impl OpenAiCompatible {
    pub fn from_config(cfg: &Config) -> Result<Option<Self>> {
        let (Some(endpoint), Some(model)) = (&cfg.provider_endpoint, &cfg.provider_model) else {
            return Ok(None);
        };
        let api_key = std::env::var("GEODUO_API_KEY")
            .ok()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .or_else(|| {
                cfg.provider_api_key
                    .clone()
                    .filter(|s| !s.trim().is_empty())
            });
        Ok(Some(
            Self::new(endpoint.clone(), model.clone(), api_key)?.with_no_think(cfg.no_think),
        ))
    }

    pub fn fallback_from_config(cfg: &Config) -> Result<Option<Self>> {
        let (Some(endpoint), Some(model)) = (&cfg.fallback_endpoint, &cfg.fallback_model) else {
            return Ok(None);
        };
        let api_key = std::env::var("GEODUO_FALLBACK_API_KEY")
            .ok()
            .or_else(|| std::env::var("GEODUO_API_KEY").ok())
            .or_else(|| std::env::var("OPENAI_API_KEY").ok());
        Ok(Some(
            Self::new(endpoint.clone(), model.clone(), api_key)?.with_no_think(cfg.no_think),
        ))
    }

    pub fn new(endpoint: String, model: String, api_key: Option<String>) -> Result<Self> {
        anyhow::ensure!(
            endpoint.starts_with("http://") || endpoint.starts_with("https://"),
            "invalid endpoint"
        );
        Ok(Self {
            endpoint,
            model,
            api_key,
            no_think: true,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()?,
        })
    }

    pub fn with_no_think(mut self, no_think: bool) -> Self {
        self.no_think = no_think;
        self
    }

    fn body(&self, request: &str, context: &str, stream: bool) -> serde_json::Value {
        let mut body = serde_json::json!({
            "model": self.model,
            "stream": stream,
            "temperature": 0,
            "messages": [
                { "role": "system", "content": ACTION_SYSTEM_PROMPT },
                { "role": "user", "content": format!("Desktop context:\n{context}\n\nRequest: {request}") }
            ]
        });
        if self.no_think {
            body["reasoning_effort"] = serde_json::json!("none");
        }
        body
    }

    /// Non-streaming completion, useful for diagnostics.
    pub async fn complete(&self, request: &str, context: &str) -> Result<String> {
        let mut builder = self.client.post(&self.endpoint);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let resp = builder
            .json(&self.body(request, context, false))
            .send()
            .await
            .context("provider request failed")?;
        let status = resp.status();
        let text = resp.text().await?;
        anyhow::ensure!(status.is_success(), "provider returned {status}: {text}");
        let json: serde_json::Value =
            serde_json::from_str(&text).context("parsing provider JSON")?;
        Ok(json["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string())
    }

    /// Consumes an SSE stream of chat completion chunks, yielding text deltas.
    pub fn stream_text(&self, request: &str, context: &str) -> TextStream<'_> {
        let mut builder = self.client.post(&self.endpoint);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let body = self.body(request, context, true);
        Box::pin(
            futures::stream::once(async move {
                let resp = builder
                    .json(&body)
                    .send()
                    .await
                    .context("provider request failed")?;
                let status = resp.status();
                anyhow::ensure!(
                    status.is_success(),
                    "provider returned {status}: {}",
                    resp.text().await?
                );
                let bytes = resp.bytes_stream();
                Ok::<_, anyhow::Error>(futures::stream::unfold(
                    (bytes, String::new()),
                    |(mut bytes, mut buffer)| async move {
                        loop {
                            if let Some(pos) = buffer.find("\n\n") {
                                let chunk: String = buffer.drain(..pos + 2).collect();
                                let mut delta = String::new();
                                for line in chunk.lines() {
                                    let Some(data) = line.strip_prefix("data: ") else {
                                        continue;
                                    };
                                    if data.trim() == "[DONE]" {
                                        return None;
                                    }
                                    if let Ok(json) =
                                        serde_json::from_str::<serde_json::Value>(data)
                                        && let Some(text) =
                                            json["choices"][0]["delta"]["content"].as_str()
                                    {
                                        delta.push_str(text);
                                    }
                                }
                                if !delta.is_empty() {
                                    return Some((Ok(delta), (bytes, buffer)));
                                }
                                continue;
                            }
                            match bytes.next().await {
                                Some(Ok(chunk)) => {
                                    buffer.push_str(&String::from_utf8_lossy(&chunk))
                                }
                                Some(Err(e)) => return Some((Err(e.into()), (bytes, buffer))),
                                None => return None,
                            }
                        }
                    },
                ))
            })
            .flat_map(
                |res| -> Pin<Box<dyn Stream<Item = Result<String>> + Send>> {
                    match res {
                        Ok(stream) => Box::pin(stream),
                        Err(e) => Box::pin(futures::stream::once(async move { Err(e) })),
                    }
                },
            ),
        )
    }
}

impl Provider for OpenAiCompatible {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            name: "openai-compatible".into(),
            endpoint: Some(self.endpoint.clone()),
            model: Some(self.model.clone()),
            api_key_present: self.api_key.is_some(),
        }
    }

    fn stream_text(&self, request: &str, context: &str) -> TextStream<'_> {
        OpenAiCompatible::stream_text(self, request, context)
    }
}

/// Parses one atomic action per line, discarding code fences and comments.
pub fn parse_action_lines(text: &str) -> Result<Vec<Action>> {
    let mut actions = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('`').trim();
        if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("json") {
            continue;
        }
        match line.parse::<Action>() {
            Ok(action) => actions.push(action),
            Err(e) => anyhow::bail!("invalid action line '{line}': {e}"),
        }
    }
    Ok(actions)
}

/// Automatic failover wrapper that enforces an optional per-session call cap
/// and switches to a fallback provider if the primary fails before emitting tokens.
pub struct FailoverProvider {
    primary: Box<dyn Provider>,
    fallback: Option<Box<dyn Provider>>,
    max_calls: Option<usize>,
    calls: std::sync::atomic::AtomicUsize,
}

impl FailoverProvider {
    pub fn new(
        primary: Box<dyn Provider>,
        fallback: Option<Box<dyn Provider>>,
        max_calls: Option<usize>,
    ) -> Self {
        Self {
            primary,
            fallback,
            max_calls,
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn calls_used(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Provider for FailoverProvider {
    fn info(&self) -> ProviderInfo {
        let mut info = self.primary.info();
        if self.fallback.is_some() {
            info.name = format!("{}+failover", info.name);
        }
        info
    }

    fn stream_text(&self, request: &str, context: &str) -> TextStream<'_> {
        let used = self.calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if let Some(cap) = self.max_calls
            && used >= cap
        {
            return Box::pin(futures::stream::once(async move {
                anyhow::bail!("provider budget cap reached ({cap} calls)")
            }));
        }
        let req = request.to_string();
        let ctx = context.to_string();
        Box::pin(async_stream_failover(
            self.primary.as_ref(),
            self.fallback.as_deref(),
            req,
            ctx,
        ))
    }
}

fn async_stream_failover<'a>(
    primary: &'a dyn Provider,
    fallback: Option<&'a dyn Provider>,
    request: String,
    context: String,
) -> impl Stream<Item = Result<String>> + Send + 'a {
    futures::stream::once(async move {
        let mut out = Vec::new();
        let mut primary_err = None;
        let stream = primary.stream_text(&request, &context);
        futures::pin_mut!(stream);
        while let Some(item) = stream.next().await {
            match item {
                Ok(delta) => out.push(Ok(delta)),
                Err(e) => {
                    primary_err = Some(e);
                    break;
                }
            }
        }
        if let Some(err) = primary_err {
            if out.is_empty()
                && let Some(fb) = fallback
            {
                tracing::warn!(%err, fallback = %fb.info().name, "primary provider failed; failing over");
                let mut fb_out = Vec::new();
                let fb_stream = fb.stream_text(&request, &context);
                futures::pin_mut!(fb_stream);
                while let Some(item) = fb_stream.next().await {
                    fb_out.push(item);
                }
                return futures::stream::iter(fb_out);
            }
            out.push(Err(err));
        }
        futures::stream::iter(out)
    })
    .flatten()
}

/// Selects the configured provider (with optional failover + budget cap),
/// then checks for an already-installed BYOS CLI (`codex` / `claude`),
/// and finally falls back to `DemoProvider` offline.
pub fn active_provider(cfg: &Config) -> Result<Box<dyn Provider>> {
    let primary: Box<dyn Provider> = if let Some(p) = OpenAiCompatible::from_config(cfg)? {
        Box::new(p)
    } else if let Some(cli) = CliProvider::auto_detect() {
        Box::new(cli)
    } else {
        Box::new(DemoProvider)
    };
    let fallback: Option<Box<dyn Provider>> =
        OpenAiCompatible::fallback_from_config(cfg)?.map(|p| Box::new(p) as Box<dyn Provider>);
    if fallback.is_some() || cfg.max_provider_calls.is_some() {
        Ok(Box::new(FailoverProvider::new(
            primary,
            fallback,
            cfg.max_provider_calls,
        )))
    } else {
        Ok(primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_action_block() {
        let text = "```\nclick 12 34\ntype \"hello\"\n# comment\ndone \"ok\"\n```";
        let actions = parse_action_lines(text).unwrap();
        assert_eq!(actions.len(), 3);
        assert_eq!(
            actions[0],
            Action::Click {
                x: 12,
                y: 34,
                button: geoduo_core::MouseButton::Left,
                count: 1
            }
        );
    }

    #[tokio::test]
    async fn demo_provider_streams_split_lines() {
        let provider = DemoProvider;
        let stream = provider.stream_text("scroll down", "");
        futures::pin_mut!(stream);
        let mut chunks = 0;
        let mut all = String::new();
        while let Some(chunk) = stream.next().await {
            all.push_str(&chunk.unwrap());
            chunks += 1;
        }
        assert!(chunks >= 3, "expected split streaming chunks, got {chunks}");
        assert_eq!(parse_action_lines(&all).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn failover_switches_on_error_and_respects_budget() {
        struct FailingProvider;
        impl Provider for FailingProvider {
            fn info(&self) -> ProviderInfo {
                ProviderInfo {
                    name: "failing".into(),
                    endpoint: None,
                    model: None,
                    api_key_present: false,
                }
            }
            fn stream_text(&self, _r: &str, _c: &str) -> TextStream<'_> {
                Box::pin(futures::stream::once(async {
                    anyhow::bail!("simulated outage")
                }))
            }
        }

        let p = FailoverProvider::new(
            Box::new(FailingProvider),
            Some(Box::new(DemoProvider)),
            Some(1),
        );
        let actions = p.stream_actions("test", "").await.unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(p.calls_used(), 1);
        assert!(p.stream_actions("second", "").await.is_err());
    }

    #[tokio::test]
    async fn openai_sse_stream_yields_deltas() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = conn.read(&mut buf);
            let body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"label \\\"hi\\\"\\n\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"done \\\"ok\\\"\\n\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
            );
            conn.write_all(response.as_bytes()).unwrap();
            conn.flush().unwrap();
        });

        let provider = OpenAiCompatible::new(
            format!("http://{addr}/v1/chat/completions"),
            "test-model".into(),
            None,
        )
        .unwrap();
        let stream = provider.stream_text("hello", "");
        futures::pin_mut!(stream);
        let mut full = String::new();
        let mut chunks = 0;
        while let Some(chunk) = stream.next().await {
            full.push_str(&chunk.unwrap());
            chunks += 1;
        }
        server.join().unwrap();
        assert_eq!(chunks, 2);
        assert_eq!(parse_action_lines(&full).unwrap().len(), 2);
    }
}
