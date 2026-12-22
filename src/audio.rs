//! Decoded sounds, playback and WAV export.

use anyhow::{Result, anyhow};
use rodio::buffer::SamplesBuffer;
use rodio::stream::{DeviceSinkBuilder, MixerDeviceSink};
use std::num::{NonZeroU16, NonZeroU32};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Sound {
    pub channels: u16,
    pub rate: u32,
    /// Interleaved samples in -1..1.
    pub samples: Vec<f32>,
    pub format: String,
}

impl Sound {
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.channels.max(1) as f32 / self.rate.max(1) as f32
    }

    /// Peak level per column, for the waveform display.
    pub fn peaks(&self, columns: usize) -> Vec<f32> {
        let chunk = self.samples.len().div_ceil(columns.max(1)).max(1);
        self.samples.chunks(chunk).map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs())).min(1.0)).collect()
    }

    pub fn to_wav(&self) -> Vec<u8> {
        let data = self.samples.len() as u32 * 2;
        let align = self.channels * 2;
        let mut w = Vec::with_capacity(44 + data as usize);
        w.extend(b"RIFF");
        w.extend((36 + data).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(self.channels.to_le_bytes());
        w.extend(self.rate.to_le_bytes());
        w.extend((self.rate * align as u32).to_le_bytes());
        w.extend(align.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(data.to_le_bytes());
        w.extend(self.samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
        w
    }
}

/// Plays one sound at a time.
pub struct Player {
    // Dropping the stream stops all output.
    stream: MixerDeviceSink,
    current: Option<rodio::Player>,
    volume: f32,
}

impl Player {
    pub fn new() -> Result<Self> {
        let mut stream = DeviceSinkBuilder::open_default_sink().map_err(|e| anyhow!("Audioausgabe: {e}"))?;
        stream.log_on_drop(false);
        Ok(Self { stream, current: None, volume: 0.7 })
    }

    /// `at` is the start position in seconds.
    pub fn play(&mut self, s: &Sound, at: f32) {
        self.stop();
        let (Some(ch), Some(rate)) = (NonZeroU16::new(s.channels), NonZeroU32::new(s.rate)) else { return };
        let skip = (at.max(0.0) * s.rate as f32) as usize * s.channels as usize;
        let data = self.surround_to_stereo(s, skip.min(s.samples.len()));
        let ch = if ch.get() > 2 { NonZeroU16::new(2).unwrap() } else { ch };
        let player = rodio::Player::connect_new(self.stream.mixer());
        player.set_volume(self.volume);
        player.append(SamplesBuffer::new(ch, rate, data));
        self.current = Some(player);
    }

    fn surround_to_stereo(&self, s: &Sound, skip: usize) -> Vec<f32> {
        let n = s.channels as usize;
        if n <= 2 {
            return s.samples[skip..].to_vec();
        }
        let gain = 1.4 / n as f32;
        s.samples[skip..]
            .chunks_exact(n)
            .flat_map(|f| {
                let mut out = [0.0f32; 2];
                f.iter().enumerate().for_each(|(i, v)| out[i % 2] += v * gain);
                out
            })
            .collect()
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.current.take() {
            p.stop();
        }
    }
    pub fn set_paused(&self, paused: bool) {
        if let Some(p) = &self.current {
            if paused { p.pause() } else { p.play() }
        }
    }
    pub fn is_playing(&self) -> bool {
        self.current.as_ref().is_some_and(|p| !p.is_paused() && !p.empty())
    }
    pub fn finished(&self) -> bool {
        self.current.as_ref().is_none_or(|p| p.empty())
    }
    /// Time since the last call to [`Self::play`].
    pub fn position(&self) -> Duration {
        self.current.as_ref().map(|p| p.get_pos()).unwrap_or_default()
    }
    pub fn volume(&self) -> f32 {
        self.volume
    }
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Some(p) = &self.current {
            p.set_volume(v);
        }
    }
}
