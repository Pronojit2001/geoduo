//! Chunked streaming ASR over any OpenAI-compatible `/audio/transcriptions` endpoint.
//!
//! A local VAD segments live PCM into partial and final utterances; each segment
//! is encoded as 16 kHz mono WAV in memory and transcribed by the configured
//! endpoint (Whisper, faster-whisper, whisper.cpp, OpenAI, etc.). Raw audio only
//! goes to the endpoint you configure; GeoDUO has no telemetry.

use crate::pcm16_rms;
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub trait PcmSource: Send + 'static {
    fn start(&mut self) -> Result<()>;
    fn drain_pcm(&self, timeout_ms: u32) -> Result<Vec<u8>>;
    fn stop(&mut self) -> Result<()>;
}

#[derive(Debug, Clone)]
pub struct AsrConfig {
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
    /// RMS energy above which audio counts as speech (16-bit PCM scale).
    pub vad_rms_threshold: f32,
    pub silence_ms: u64,
    pub partial_interval_ms: u64,
    pub min_speech_ms: u64,
    pub max_utterance_ms: u64,
}

impl AsrConfig {
    pub fn new(endpoint: String, model: String, api_key: Option<String>) -> Self {
        Self {
            endpoint,
            model,
            api_key,
            vad_rms_threshold: 350.0,
            silence_ms: 450,
            partial_interval_ms: 700,
            min_speech_ms: 250,
            max_utterance_ms: 15_000,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum VadEvent {
    None,
    Partial(Vec<u8>),
    Final(Vec<u8>),
}

/// Pure voice-activity segmenter: accumulates speech PCM and emits periodic
/// partials plus a final utterance after silence or a maximum duration.
pub struct VadSegmenter {
    threshold: f32,
    silence: Duration,
    partial_interval: Duration,
    min_speech: Duration,
    max_utterance: Duration,
    buf: Vec<u8>,
    speaking: bool,
    speech_start: Option<Instant>,
    last_voice: Option<Instant>,
    last_partial: Option<Instant>,
}

impl VadSegmenter {
    pub fn new(cfg: &AsrConfig) -> Self {
        Self {
            threshold: cfg.vad_rms_threshold,
            silence: Duration::from_millis(cfg.silence_ms),
            partial_interval: Duration::from_millis(cfg.partial_interval_ms),
            min_speech: Duration::from_millis(cfg.min_speech_ms),
            max_utterance: Duration::from_millis(cfg.max_utterance_ms),
            buf: Vec::new(),
            speaking: false,
            speech_start: None,
            last_voice: None,
            last_partial: None,
        }
    }

    pub fn push(&mut self, pcm: &[u8], now: Instant) -> VadEvent {
        if pcm.is_empty() {
            return VadEvent::None;
        }
        let voiced = pcm16_rms(pcm) >= self.threshold;
        // Keep trailing silence (~100 ms) so final consonants are not clipped.
        self.buf.extend_from_slice(pcm);
        if voiced {
            if !self.speaking {
                self.speaking = true;
                self.speech_start = Some(now);
                self.last_partial = Some(now);
            }
            self.last_voice = Some(now);
        }
        if !self.speaking {
            self.buf.clear();
            return VadEvent::None;
        }
        let started = self.speech_start.unwrap_or(now);
        let long_enough = now.duration_since(started) >= self.min_speech;
        let silent = self
            .last_voice
            .is_some_and(|t| now.duration_since(t) >= self.silence);
        let too_long = now.duration_since(started) >= self.max_utterance;
        if (silent && long_enough) || too_long {
            let final_pcm = std::mem::take(&mut self.buf);
            self.speaking = false;
            self.speech_start = None;
            self.last_voice = None;
            self.last_partial = None;
            return VadEvent::Final(final_pcm);
        }
        if self
            .last_partial
            .is_some_and(|t| now.duration_since(t) >= self.partial_interval)
            && long_enough
        {
            self.last_partial = Some(now);
            return VadEvent::Partial(self.buf.clone());
        }
        VadEvent::None
    }

    pub fn flush(&mut self) -> VadEvent {
        if self.buf.is_empty() {
            VadEvent::None
        } else {
            VadEvent::Final(std::mem::take(&mut self.buf))
        }
    }
}

/// Encodes raw 16-bit signed little-endian mono PCM as a minimal WAV file.
pub fn encode_wav_pcm16(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let pcm = &pcm[..pcm.len() - pcm.len() % 2];
    let byte_rate = sample_rate * 2;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[derive(Debug, Default)]
struct AsrState {
    partials: VecDeque<String>,
    finals: VecDeque<String>,
    stop_requested: bool,
    error: Option<String>,
}

/// Streaming ASR implementing `geoduo_voice::StreamingAsr` with local VAD +
/// chunked HTTP transcription.
pub struct WhisperAsr<S: PcmSource> {
    source: Arc<Mutex<S>>,
    cfg: AsrConfig,
    state: Arc<Mutex<AsrState>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl<S: PcmSource> WhisperAsr<S> {
    pub fn new(source: S, cfg: AsrConfig) -> Self {
        Self {
            source: Arc::new(Mutex::new(source)),
            cfg,
            state: Arc::new(Mutex::new(AsrState::default())),
            worker: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    fn transcribe(client: &reqwest::Client, cfg: &AsrConfig, pcm: &[u8]) -> Result<Option<String>> {
        if pcm.len() < 320 {
            return Ok(None);
        }
        let wav = encode_wav_pcm16(pcm, crate::PCM_SAMPLE_RATE);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let form = reqwest::multipart::Form::new()
                .text("model", cfg.model.clone())
                .text("response_format", "text")
                .part(
                    "file",
                    reqwest::multipart::Part::bytes(wav)
                        .file_name("chunk.wav")
                        .mime_str("audio/wav")?,
                );
            let mut builder = client.post(&cfg.endpoint);
            if let Some(key) = &cfg.api_key {
                builder = builder.bearer_auth(key);
            }
            let resp = builder.multipart(form).send().await?;
            let status = resp.status();
            let body = resp.text().await?;
            if !status.is_success() {
                tracing::warn!(%status, "ASR endpoint error");
                return Ok(None);
            }
            let text = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v["text"].as_str().map(str::to_string))
                .unwrap_or(body);
            let text = text.trim().to_string();
            Ok((!text.is_empty()).then_some(text))
        })
    }

    fn worker_loop(source: Arc<Mutex<S>>, cfg: AsrConfig, state: Arc<Mutex<AsrState>>) {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                state.lock().expect("asr mutex poisoned").error = Some(e.to_string());
                return;
            }
        };
        let mut vad = VadSegmenter::new(&cfg);
        loop {
            let stop = state.lock().expect("asr mutex poisoned").stop_requested;
            let pcm = match source.lock().expect("pcm mutex poisoned").drain_pcm(50) {
                Ok(pcm) => pcm,
                Err(e) => {
                    state.lock().expect("asr mutex poisoned").error = Some(e.to_string());
                    break;
                }
            };
            let now = Instant::now();
            match vad.push(&pcm, now) {
                VadEvent::Partial(chunk) => {
                    if let Ok(Some(text)) = Self::transcribe(&client, &cfg, &chunk) {
                        state
                            .lock()
                            .expect("asr mutex poisoned")
                            .partials
                            .push_back(text);
                    }
                }
                VadEvent::Final(chunk) => {
                    if let Ok(Some(text)) = Self::transcribe(&client, &cfg, &chunk) {
                        state
                            .lock()
                            .expect("asr mutex poisoned")
                            .finals
                            .push_back(text);
                    }
                }
                VadEvent::None => {}
            }
            if stop {
                if let VadEvent::Final(chunk) = vad.flush()
                    && let Ok(Some(text)) = Self::transcribe(&client, &cfg, &chunk)
                {
                    state
                        .lock()
                        .expect("asr mutex poisoned")
                        .finals
                        .push_back(text);
                }
                break;
            }
        }
        let _ = source.lock().expect("pcm mutex poisoned").stop();
    }
}

impl<S: PcmSource> crate::StreamingAsr for WhisperAsr<S> {
    fn start(&mut self) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        {
            let mut state = self.state.lock().expect("asr mutex poisoned");
            *state = AsrState::default();
        }
        self.source.lock().expect("pcm mutex poisoned").start()?;
        let source = self.source.clone();
        let state = self.state.clone();
        let cfg = self.cfg.clone();
        self.worker = Some(
            std::thread::Builder::new()
                .name("geoduo-asr".into())
                .spawn(move || Self::worker_loop(source, cfg, state))?,
        );
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.state
            .lock()
            .expect("asr mutex poisoned")
            .stop_requested = true;
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        Ok(())
    }

    fn poll_partial(&mut self) -> Result<Option<String>> {
        Ok(self
            .state
            .lock()
            .expect("asr mutex poisoned")
            .partials
            .pop_front())
    }

    fn poll_final(&mut self) -> Result<Option<String>> {
        let mut state = self.state.lock().expect("asr mutex poisoned");
        if let Some(err) = state.error.take() {
            anyhow::bail!("ASR worker failed: {err}");
        }
        Ok(state.finals.pop_front())
    }
}

impl<S: PcmSource> Drop for WhisperAsr<S> {
    fn drop(&mut self) {
        let _ = crate::StreamingAsr::stop(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(ms: u32) -> Vec<u8> {
        let samples = (crate::PCM_SAMPLE_RATE * ms / 1000) as usize;
        (0..samples).flat_map(|_| 6000i16.to_le_bytes()).collect()
    }

    fn silence(ms: u32) -> Vec<u8> {
        vec![0u8; (crate::PCM_SAMPLE_RATE * ms / 1000 * 2) as usize]
    }

    #[test]
    fn wav_header_is_valid() {
        let wav = encode_wav_pcm16(&tone(100), crate::PCM_SAMPLE_RATE);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 3200);
        assert_eq!(wav.len(), 44 + 3200);
    }

    #[test]
    fn vad_emits_partial_then_final_after_silence() {
        let mut cfg = AsrConfig::new("http://127.0.0.1:1".into(), "whisper".into(), None);
        cfg.silence_ms = 200;
        cfg.partial_interval_ms = 300;
        cfg.min_speech_ms = 200;
        let mut vad = VadSegmenter::new(&cfg);
        let mut now = Instant::now();
        assert_eq!(vad.push(&tone(100), now), VadEvent::None);
        now += Duration::from_millis(350);
        assert!(matches!(vad.push(&tone(100), now), VadEvent::Partial(_)));
        now += Duration::from_millis(150);
        assert_eq!(vad.push(&silence(150), now), VadEvent::None);
        now += Duration::from_millis(250);
        assert!(matches!(vad.push(&silence(100), now), VadEvent::Final(_)));
    }

    #[test]
    fn vad_filters_silence() {
        let cfg = AsrConfig::new("http://127.0.0.1:1".into(), "whisper".into(), None);
        let mut vad = VadSegmenter::new(&cfg);
        assert_eq!(vad.push(&silence(500), Instant::now()), VadEvent::None);
        assert!(vad.buf.is_empty());
    }
}
