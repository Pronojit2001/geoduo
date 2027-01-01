//! Zero-setup voice transcription using Google Gemini's native audio input.
//!
//! When the user has a Gemini API key in GeoDUO Settings (and no separate
//! Whisper server configured), clicking **Talk** records 16 kHz mono WAV via
//! `WinMic`, segments utterances with local VAD, and transcribes them straight
//! through Gemini — no extra downloads or local server needed.

use crate::whisper::{AsrConfig, PcmSource, VadEvent, VadSegmenter, encode_wav_pcm16};
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Minimal RFC 4648 base64 encoder (zero extra dependencies).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 {
            chunk[1] as usize
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            chunk[2] as usize
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 63] as char);
        out.push(TABLE[(n >> 12) & 63] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(n >> 6) & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[n & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Debug, Default)]
struct State {
    finals: VecDeque<String>,
    stop_requested: bool,
    error: Option<String>,
}

/// Streaming ASR backed by Gemini `generateContent` with inline `audio/wav`.
pub struct GeminiAsr<S: PcmSource> {
    source: Arc<Mutex<S>>,
    api_key: String,
    model: String,
    vad_cfg: AsrConfig,
    state: Arc<Mutex<State>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl<S: PcmSource> GeminiAsr<S> {
    pub fn new(source: S, api_key: String, model: String) -> Self {
        let vad_cfg = AsrConfig::new(String::new(), model.clone(), Some(api_key.clone()));
        Self {
            source: Arc::new(Mutex::new(source)),
            api_key,
            model,
            vad_cfg,
            state: Arc::new(Mutex::new(State::default())),
            worker: None,
        }
    }

    fn transcribe_wav(
        client: &reqwest::Client,
        api_key: &str,
        model: &str,
        pcm: &[u8],
    ) -> Result<Option<String>> {
        if pcm.len() < 3200 {
            return Ok(None);
        }
        let wav = encode_wav_pcm16(pcm, crate::PCM_SAMPLE_RATE);
        let b64 = base64_encode(&wav);
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
        );
        let body = serde_json::json!({
            "contents": [{
                "parts": [
                    { "text": "Transcribe the spoken English command verbatim. Return ONLY the command words, no quotes, no punctuation unless essential, no commentary. If there is only silence or noise, return empty." },
                    { "inline_data": { "mime_type": "audio/wav", "data": b64 } }
                ]
            }],
            "generationConfig": { "temperature": 0 }
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let resp = client.post(&url).json(&body).send().await?;
            let status = resp.status();
            let text = resp.text().await?;
            if !status.is_success() {
                tracing::warn!(%status, "Gemini STT error: {text}");
                anyhow::bail!("Gemini STT returned {status}: {text}");
            }
            let json: serde_json::Value = serde_json::from_str(&text)?;
            let out = json["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_string();
            Ok((!out.is_empty()).then_some(out))
        })
    }

    fn worker_loop(
        source: Arc<Mutex<S>>,
        api_key: String,
        model: String,
        vad_cfg: AsrConfig,
        state: Arc<Mutex<State>>,
    ) {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                state.lock().expect("gemini asr poisoned").error = Some(e.to_string());
                return;
            }
        };
        let mut vad = VadSegmenter::new(&vad_cfg);
        loop {
            let stop = state.lock().expect("gemini asr poisoned").stop_requested;
            let pcm = match source.lock().expect("pcm poisoned").drain_pcm(50) {
                Ok(p) => p,
                Err(e) => {
                    state.lock().expect("gemini asr poisoned").error = Some(e.to_string());
                    break;
                }
            };
            if let VadEvent::Final(chunk) = vad.push(&pcm, Instant::now()) {
                match Self::transcribe_wav(&client, &api_key, &model, &chunk) {
                    Ok(Some(text)) => {
                        state
                            .lock()
                            .expect("gemini asr poisoned")
                            .finals
                            .push_back(text);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        state.lock().expect("gemini asr poisoned").error = Some(e.to_string());
                    }
                }
            }
            if stop {
                if let VadEvent::Final(chunk) = vad.flush()
                    && let Ok(Some(text)) = Self::transcribe_wav(&client, &api_key, &model, &chunk)
                {
                    state
                        .lock()
                        .expect("gemini asr poisoned")
                        .finals
                        .push_back(text);
                }
                break;
            }
        }
        let _ = source.lock().expect("pcm poisoned").stop();
    }
}

impl<S: PcmSource> crate::StreamingAsr for GeminiAsr<S> {
    fn start(&mut self) -> Result<()> {
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            return Ok(());
        }
        *self.state.lock().expect("gemini asr poisoned") = State::default();
        self.source.lock().expect("pcm poisoned").start()?;
        let source = self.source.clone();
        let api_key = self.api_key.clone();
        let model = self.model.clone();
        let vad_cfg = self.vad_cfg.clone();
        let state = self.state.clone();
        self.worker = Some(
            std::thread::Builder::new()
                .name("geoduo-gemini-asr".into())
                .spawn(move || Self::worker_loop(source, api_key, model, vad_cfg, state))?,
        );
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.state
            .lock()
            .expect("gemini asr poisoned")
            .stop_requested = true;
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
        Ok(())
    }

    fn poll_partial(&mut self) -> Result<Option<String>> {
        Ok(None)
    }

    fn poll_final(&mut self) -> Result<Option<String>> {
        let mut st = self.state.lock().expect("gemini asr poisoned");
        if let Some(err) = st.error.take() {
            anyhow::bail!("Gemini voice error: {err}");
        }
        Ok(st.finals.pop_front())
    }
}

impl<S: PcmSource> Drop for GeminiAsr<S> {
    fn drop(&mut self) {
        let _ = crate::StreamingAsr::stop(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"GeoDUO"), "R2VvRFVP");
    }
}
