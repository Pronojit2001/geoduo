//! Windows native microphone capture (winmm waveIn) and offline TTS (SAPI ISpVoice).

use crate::{PCM_SAMPLE_RATE, TextToSpeech};
use anyhow::{Result, bail};
use std::mem::size_of;
use std::sync::{Mutex, mpsc};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveInAddBuffer, waveInClose,
    waveInOpen, waveInPrepareHeader, waveInReset, waveInStart, waveInStop, waveInUnprepareHeader,
};
use windows::Win32::Media::Speech::{ISpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK, SpVoice};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, PSTR};

pub const MIC_SAMPLE_RATE: u32 = PCM_SAMPLE_RATE;
const BUFFER_MS: u32 = 100;
const BUFFER_COUNT: usize = 4;

struct MicState {
    hwi: windows::Win32::Media::Audio::HWAVEIN,
    event: HANDLE,
    buffers: Vec<Vec<u8>>,
    headers: Vec<WAVEHDR>,
    active: bool,
}

unsafe impl Send for MicState {}

/// Event-driven 16 kHz mono 16-bit PCM microphone capture.
pub struct WinMic {
    state: Mutex<Option<MicState>>,
}

unsafe impl Send for WinMic {}
unsafe impl Sync for WinMic {}

impl WinMic {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(None),
        }
    }

    pub fn is_active(&self) -> bool {
        self.state
            .lock()
            .expect("mic mutex poisoned")
            .as_ref()
            .is_some_and(|s| s.active)
    }

    pub fn start(&self) -> Result<()> {
        let mut slot = self.state.lock().expect("mic mutex poisoned");
        if slot.is_some() {
            bail!("microphone already capturing");
        }
        let wfx = WAVEFORMATEX {
            wFormatTag: 1, // WAVE_FORMAT_PCM
            nChannels: 1,
            nSamplesPerSec: MIC_SAMPLE_RATE,
            nAvgBytesPerSec: MIC_SAMPLE_RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let event = unsafe { CreateEventW(None, false, false, None) }?;
        let mut hwi = windows::Win32::Media::Audio::HWAVEIN::default();
        let err = unsafe {
            waveInOpen(
                Some(&mut hwi),
                WAVE_MAPPER,
                &wfx,
                event.0 as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if err != 0 {
            let _ = unsafe { CloseHandle(event) };
            bail!("waveInOpen failed with MMSYSERR code {err} (no microphone?)");
        }

        let buf_len = (MIC_SAMPLE_RATE * BUFFER_MS / 1000 * 2) as usize;
        let mut buffers = Vec::with_capacity(BUFFER_COUNT);
        let mut headers = Vec::with_capacity(BUFFER_COUNT);
        for _ in 0..BUFFER_COUNT {
            buffers.push(vec![0u8; buf_len]);
            headers.push(WAVEHDR::default());
        }
        let mut state = MicState {
            hwi,
            event,
            buffers,
            headers,
            active: false,
        };
        let hdr_size = size_of::<WAVEHDR>() as u32;
        for i in 0..BUFFER_COUNT {
            let len = state.buffers[i].len() as u32;
            state.headers[i].lpData = PSTR(state.buffers[i].as_mut_ptr());
            state.headers[i].dwBufferLength = len;
            let err = unsafe { waveInPrepareHeader(state.hwi, &mut state.headers[i], hdr_size) };
            if err != 0 {
                let _ = Self::cleanup(state);
                bail!("waveInPrepareHeader failed with code {err}");
            }
            let err = unsafe { waveInAddBuffer(state.hwi, &mut state.headers[i], hdr_size) };
            if err != 0 {
                let _ = Self::cleanup(state);
                bail!("waveInAddBuffer failed with code {err}");
            }
        }
        let err = unsafe { waveInStart(state.hwi) };
        if err != 0 {
            let _ = Self::cleanup(state);
            bail!("waveInStart failed with code {err}");
        }
        state.active = true;
        *slot = Some(state);
        Ok(())
    }

    /// Wait up to `timeout_ms` for completed PCM buffers; returns interleaved PCM bytes.
    pub fn drain_pcm(&self, timeout_ms: u32) -> Result<Vec<u8>> {
        let mut slot = self.state.lock().expect("mic mutex poisoned");
        let Some(state) = slot.as_mut() else {
            bail!("microphone is not capturing");
        };
        let wait = unsafe { WaitForSingleObject(state.event, timeout_ms) };
        if wait != WAIT_OBJECT_0 {
            return Ok(Vec::new());
        }
        let hdr_size = size_of::<WAVEHDR>() as u32;
        let mut out = Vec::new();
        for i in 0..state.headers.len() {
            if state.headers[i].dwFlags & WHDR_DONE == 0 {
                continue;
            }
            let recorded = (state.headers[i].dwBytesRecorded as usize).min(state.buffers[i].len());
            out.extend_from_slice(&state.buffers[i][..recorded]);
            unsafe {
                let _ = waveInUnprepareHeader(state.hwi, &mut state.headers[i], hdr_size);
            }
            state.headers[i].dwFlags = 0;
            state.headers[i].dwBytesRecorded = 0;
            let err = unsafe { waveInPrepareHeader(state.hwi, &mut state.headers[i], hdr_size) };
            if err == 0 {
                unsafe {
                    let _ = waveInAddBuffer(state.hwi, &mut state.headers[i], hdr_size);
                }
            }
        }
        Ok(out)
    }

    pub fn stop(&self) -> Result<()> {
        let mut slot = self.state.lock().expect("mic mutex poisoned");
        if let Some(state) = slot.take() {
            Self::cleanup(state)?;
        }
        Ok(())
    }

    fn cleanup(mut state: MicState) -> Result<()> {
        state.active = false;
        unsafe {
            let _ = waveInStop(state.hwi);
            let _ = waveInReset(state.hwi);
            let hdr_size = size_of::<WAVEHDR>() as u32;
            for hdr in &mut state.headers {
                let _ = waveInUnprepareHeader(state.hwi, hdr, hdr_size);
            }
            let err = waveInClose(state.hwi);
            let _ = CloseHandle(state.event);
            if err != 0 {
                bail!("waveInClose failed with code {err}");
            }
        }
        Ok(())
    }
}

impl Default for WinMic {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WinMic {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

enum TtsCommand {
    Speak(String, bool),
    Stop,
    Shutdown,
}

/// Offline Windows SAPI voice (no network, no API key).
pub struct WinSapiTts {
    tx: Option<mpsc::Sender<TtsCommand>>,
}

unsafe impl Send for WinSapiTts {}
unsafe impl Sync for WinSapiTts {}

impl WinSapiTts {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<TtsCommand>();
        let spawned = std::thread::Builder::new()
            .name("geoduo-sapi".into())
            .spawn(move || {
                // SAPI requires a single-threaded apartment on its owning thread.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let voice: Result<ISpVoice> =
                    unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER) }
                        .map_err(|e| anyhow::anyhow!("creating SAPI voice: {e}"));
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        TtsCommand::Speak(text, barge_in) => {
                            if let Ok(voice) = &voice {
                                let mut flags = SPF_ASYNC.0 as u32;
                                if barge_in {
                                    flags |= SPF_PURGEBEFORESPEAK.0 as u32;
                                }
                                let wide = HSTRING::from(text.as_str());
                                let _ = unsafe { voice.Speak(&wide, flags, None) };
                            }
                        }
                        TtsCommand::Stop => {
                            if let Ok(voice) = &voice {
                                let empty = HSTRING::from("");
                                let _ = unsafe {
                                    voice.Speak(&empty, SPF_PURGEBEFORESPEAK.0 as u32, None)
                                };
                            }
                        }
                        TtsCommand::Shutdown => break,
                    }
                }
                unsafe { CoUninitialize() };
            });
        Self {
            tx: spawned.ok().map(|_| tx),
        }
    }
}

impl Default for WinSapiTts {
    fn default() -> Self {
        Self::new()
    }
}

impl TextToSpeech for WinSapiTts {
    fn speak(&self, text: &str, barge_in: bool) -> Result<()> {
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("SAPI thread unavailable"))?;
        tx.send(TtsCommand::Speak(text.to_string(), barge_in))
            .map_err(|e| anyhow::anyhow!("SAPI channel closed: {e}"))
    }

    fn stop(&self) -> Result<()> {
        if let Some(tx) = &self.tx {
            let _ = tx.send(TtsCommand::Stop);
        }
        Ok(())
    }
}

impl Drop for WinSapiTts {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(TtsCommand::Shutdown);
        }
    }
}
