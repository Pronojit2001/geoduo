//! Voice interfaces: streaming ASR, local TTS, and mid-flight steering.
//!
//! Phase 0 ships the transcript-level `Steerer` and state machine so that
//! native audio backends (Phase 2) plug in without changing the agent loop.

use anyhow::Result;
use geoduo_core::SteeringHub;
use serde::{Deserialize, Serialize};

/// Default microphone PCM format: 16 kHz, mono, 16-bit signed little-endian.
pub const PCM_SAMPLE_RATE: u32 = 16_000;

pub mod gemini_stt;
pub mod whisper;
#[cfg(windows)]
mod windows_audio;

pub use gemini_stt::{GeminiAsr, base64_encode};
pub use whisper::{AsrConfig, PcmSource, VadEvent, VadSegmenter, WhisperAsr, encode_wav_pcm16};
#[cfg(windows)]
pub use windows_audio::{WinMic, WinSapiTts};

/// RMS amplitude of interleaved 16-bit signed little-endian PCM.
pub fn pcm16_rms(pcm: &[u8]) -> f32 {
    let samples = pcm.len() / 2;
    if samples == 0 {
        return 0.0;
    }
    let mut sum = 0u64;
    for chunk in pcm.as_chunks::<2>().0 {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]) as i64;
        sum += (s * s) as u64;
    }
    (sum as f32 / samples as f32).sqrt()
}

#[cfg(windows)]
impl PcmSource for WinMic {
    fn start(&mut self) -> Result<()> {
        WinMic::start(self)
    }
    fn drain_pcm(&self, timeout_ms: u32) -> Result<Vec<u8>> {
        WinMic::drain_pcm(self, timeout_ms)
    }
    fn stop(&mut self) -> Result<()> {
        WinMic::stop(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoicePhase {
    Idle,
    Listening,
    Acting,
    AwaitingConfirm,
}

/// Streaming speech-to-text backend. Emits finalized utterances and partials
/// while the user is still speaking.
pub trait StreamingAsr: Send + Sync {
    fn start(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    /// Poll for the latest partial transcript, if any.
    fn poll_partial(&mut self) -> Result<Option<String>>;
    /// Poll for a finalized utterance, if any.
    fn poll_final(&mut self) -> Result<Option<String>>;
}

/// Text-to-speech backend for spoken replies alongside acting (full duplex).
pub trait TextToSpeech: Send + Sync {
    fn speak(&self, text: &str, barge_in: bool) -> Result<()>;
    fn stop(&self) -> Result<()>;
}

pub struct NullAsr;
impl StreamingAsr for NullAsr {
    fn start(&mut self) -> Result<()> {
        anyhow::bail!("no native ASR backend configured (Phase 2)")
    }
    fn stop(&mut self) -> Result<()> {
        Ok(())
    }
    fn poll_partial(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
    fn poll_final(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
}

pub struct NullTts;
impl TextToSpeech for NullTts {
    fn speak(&self, _text: &str, _barge_in: bool) -> Result<()> {
        anyhow::bail!("no native TTS backend configured (Phase 2)")
    }
    fn stop(&self) -> Result<()> {
        Ok(())
    }
}

/// Feeds word-boundary partials into `SteeringHub` so the user can redirect
/// an in-flight task after only a few words.
pub struct PartialSteerer {
    hub: SteeringHub,
    min_words: usize,
    last_emitted: String,
}

impl PartialSteerer {
    pub fn new(hub: SteeringHub, min_words: usize) -> Self {
        Self {
            hub,
            min_words: min_words.max(1),
            last_emitted: String::new(),
        }
    }

    pub fn on_partial(&mut self, transcript: &str) -> Option<String> {
        let words: Vec<&str> = transcript.split_whitespace().collect();
        if words.len() < self.min_words {
            return None;
        }
        let prefix = words[..words.len() - 1].join(" ");
        if prefix == self.last_emitted || prefix.is_empty() {
            return None;
        }
        self.last_emitted = prefix.clone();
        self.hub.push_partial(&prefix);
        self.hub.commit_partial()
    }

    pub fn on_final(&mut self, transcript: &str) {
        self.last_emitted.clear();
        self.hub.push_utterance(transcript);
    }

    pub fn hub(&self) -> &SteeringHub {
        &self.hub
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_detects_silence_and_tone() {
        assert_eq!(pcm16_rms(&[0u8; 320]), 0.0);
        let tone: Vec<u8> = (0..160).flat_map(|_| 8000i16.to_le_bytes()).collect();
        assert!(pcm16_rms(&tone) > 7000.0);
    }

    #[test]
    fn emits_steering_before_final_transcript() {
        let mut steerer = PartialSteerer::new(SteeringHub::new(), 3);
        assert_eq!(steerer.on_partial("open youtube"), None);
        assert_eq!(
            steerer.on_partial("open youtube and").as_deref(),
            Some("open youtube")
        );
        assert_eq!(
            steerer.on_partial("open youtube and play").as_deref(),
            Some("open youtube and")
        );
    }
}
