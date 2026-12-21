//! Local WAV/PCM call recording powered by `cpal`.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Write a standard 44-byte RIFF/WAVE 16-bit PCM header at the start of `writer`.
pub fn write_wav_header<W: Write>(
    writer: &mut W,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
) -> std::io::Result<()> {
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let riff_size = 36u32.saturating_add(data_bytes);

    writer.write_all(b"RIFF")?;
    writer.write_all(&riff_size.to_le_bytes())?;
    writer.write_all(b"WAVE")?;
    writer.write_all(b"fmt ")?;
    writer.write_all(&16u32.to_le_bytes())?; // PCM subchunk size
    writer.write_all(&1u16.to_le_bytes())?; // AudioFormat = 1 (PCM)
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&byte_rate.to_le_bytes())?;
    writer.write_all(&block_align.to_le_bytes())?;
    writer.write_all(&16u16.to_le_bytes())?; // BitsPerSample = 16
    writer.write_all(b"data")?;
    writer.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}

/// Active call recording handle. Dropping or calling `stop()` finalizes the WAV header.
pub struct CallRecorderHandle {
    pub path: PathBuf,
    stop: Arc<AtomicBool>,
    samples_written: Arc<AtomicU64>,
    started_at: std::time::Instant,
    thread: Option<JoinHandle<()>>,
}

impl CallRecorderHandle {
    pub fn start() -> Result<Self> {
        let dir = crate::account_manager::ensure_media_cache_dir()
            .parent()
            .map(|p| p.join("call_recordings"))
            .unwrap_or_else(|| PathBuf::from("call_recordings"));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("call_{}.wav", crate::login::unix_now()));

        let stop = Arc::new(AtomicBool::new(false));
        let samples_written = Arc::new(AtomicU64::new(0));
        let stop_bg = stop.clone();
        let samples_bg = samples_written.clone();
        let path_bg = path.clone();

        let thread = thread::spawn(move || {
            if let Err(e) = record_loop(&path_bg, stop_bg, samples_bg) {
                eprintln!("[call_record] error: {e}");
            }
        });

        Ok(Self {
            path,
            stop,
            samples_written,
            started_at: std::time::Instant::now(),
            thread: Some(thread),
        })
    }

    pub fn elapsed_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn samples(&self) -> u64 {
        self.samples_written.load(Ordering::Relaxed)
    }

    pub fn stop(mut self) -> (PathBuf, u64) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let secs = self.started_at.elapsed().as_secs();
        (self.path.clone(), secs)
    }
}

impl Drop for CallRecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn record_loop(
    path: &PathBuf,
    stop: Arc<AtomicBool>,
    samples_written: Arc<AtomicU64>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| anyhow!("Không tìm thấy micro để ghi âm cuộc gọi"))?;
    let supported = device.default_input_config()?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels();
    let config: cpal::StreamConfig = supported.into();

    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    write_wav_header(&mut writer, sample_rate, channels, 0)?;
    let writer = Arc::new(Mutex::new(writer));
    let writer_cb = writer.clone();
    let samples_cb = samples_written.clone();

    let stream = device.build_input_stream(
        &config,
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            if let Ok(mut w) = writer_cb.lock() {
                for &s in data {
                    let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    let _ = w.write_all(&pcm.to_le_bytes());
                }
                samples_cb.fetch_add(data.len() as u64, Ordering::Relaxed);
            }
        },
        |err| eprintln!("[call_record] stream error: {err}"),
        None,
    )?;

    stream.play()?;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(std::time::Duration::from_millis(80));
    }
    drop(stream);

    if let Ok(mut w) = writer.lock() {
        let _ = w.flush();
        let data_bytes = (samples_written.load(Ordering::Relaxed) * 2).min(u32::MAX as u64) as u32;
        if w.seek(SeekFrom::Start(0)).is_ok() {
            let _ = write_wav_header(&mut *w, sample_rate, channels, data_bytes);
        }
        let _ = w.flush();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_valid_riff_wave() {
        let mut buf = Vec::new();
        write_wav_header(&mut buf, 48000, 1, 96000).expect("header");
        assert_eq!(buf.len(), 44);
        assert_eq!(&buf[0..4], b"RIFF");
        assert_eq!(&buf[8..12], b"WAVE");
        assert_eq!(&buf[12..16], b"fmt ");
        assert_eq!(&buf[36..40], b"data");
        assert_eq!(u32::from_le_bytes([buf[40], buf[41], buf[42], buf[43]]), 96000);
    }
}
