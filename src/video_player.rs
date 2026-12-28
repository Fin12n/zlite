use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerBackendStatus {
    Ready,
    MissingFfmpeg,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct VideoPlaybackSnapshot {
    pub playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub muted: bool,
    pub volume: f32,
    pub ended: bool,
    pub backend: PlayerBackendStatus,
}

pub fn compute_download_percent(downloaded: u64, total: Option<u64>) -> u8 {
    match total {
        Some(t) if t > 0 => {
            let p = (downloaded as u128).saturating_mul(100) / t as u128;
            if p > 100 {
                100
            } else {
                p as u8
            }
        }
        _ => 0,
    }
}

pub fn clamp_seek_secs(target: f64, duration: f64) -> f64 {
    let t = if target.is_finite() && target > 0.0 {
        target
    } else {
        0.0
    };
    let hi = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        0.0
    };
    if t > hi {
        hi
    } else {
        t
    }
}

pub fn target_decode_dimensions(src_w: u32, src_h: u32, max_edge: u32) -> (u32, u32) {
    fn even_up(v: f64) -> u32 {
        let r = v.round() as i64;
        let e = if r % 2 == 0 { r } else { r + 1 };
        if e < 2 {
            2
        } else {
            e as u32
        }
    }
    let sw = src_w.max(1) as f64;
    let sh = src_h.max(1) as f64;
    let scale = if max_edge > 0 {
        let m = max_edge as f64 / sw.max(sh);
        if m < 1.0 {
            m
        } else {
            1.0
        }
    } else {
        1.0
    };
    (even_up(sw * scale), even_up(sh * scale))
}

fn sanitize_volume(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        0.0
    } else if v >= 1.0 {
        1.0
    } else {
        v
    }
}

fn sanitize_fps(f: f64) -> f64 {
    if f.is_finite() && f > 0.0 {
        if f > 240.0 {
            240.0
        } else {
            f
        }
    } else {
        30.0
    }
}

fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    }
}

struct SharedState {
    playing: bool,
    ended: bool,
    position_secs: f64,
}

struct AudioFlags {
    muted: AtomicBool,
    volume_bits: AtomicU32,
}

impl AudioFlags {
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }
}

struct ProbeInfo {
    duration_secs: f64,
    width: u32,
    height: u32,
    fps: f64,
}

pub fn parse_ffmpeg_probe_output(text: &str) -> Option<(f64, u32, u32, f64)> {
    let mut duration_secs = 0.0f64;
    if let Some(rest) = text.split("Duration: ").nth(1) {
        let token: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ':' || *c == '.')
            .collect();
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() == 3 {
            let h: f64 = parts[0].parse().unwrap_or(0.0);
            let m: f64 = parts[1].parse().unwrap_or(0.0);
            let s: f64 = parts[2].parse().unwrap_or(0.0);
            duration_secs = h * 3600.0 + m * 60.0 + s;
        }
    }
    let mut width = 0u32;
    let mut height = 0u32;
    let mut fps = 0.0f64;
    let mut fps_via_tbr = 0.0f64;
    for line in text.lines() {
        if !line.contains("Video:") {
            continue;
        }
        let tokens: Vec<&str> =
            line.split(|c: char| c.is_whitespace() || c == ',').collect();
        for tok in &tokens {
            if let Some((a, b)) = tok.split_once('x') {
                if let (Ok(w), Ok(h)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    if w > 0 && h > 0 {
                        width = w;
                        height = h;
                    }
                }
            }
        }
        let mut prev: Option<&str> = None;
        for tok in &tokens {
            if fps == 0.0 {
                if let Some(num) = tok.strip_suffix("fps") {
                    if let Ok(v) = num.parse::<f64>() {
                        if v > 0.0 {
                            fps = v;
                        }
                    }
                }
            }
            if fps_via_tbr == 0.0 {
                if let Some(num) = tok.strip_suffix("tbr") {
                    if let Ok(v) = num.parse::<f64>() {
                        if v > 0.0 {
                            fps_via_tbr = v;
                        }
                    }
                }
            }
            if fps == 0.0 && *tok == "fps" {
                if let Some(p) = prev {
                    if let Ok(v) = p.parse::<f64>() {
                        if v > 0.0 {
                            fps = v;
                        }
                    }
                }
            }
            if fps_via_tbr == 0.0 && *tok == "tbr" {
                if let Some(p) = prev {
                    if let Ok(v) = p.parse::<f64>() {
                        if v > 0.0 {
                            fps_via_tbr = v;
                        }
                    }
                }
            }
            prev = Some(tok);
        }
        break;
    }
    if width == 0 || height == 0 {
        return None;
    }
    let fps = if fps > 0.0 { fps } else { fps_via_tbr };
    Some((duration_secs, width, height, sanitize_fps(fps)))
}

fn parse_ffmpeg_probe(text: &str) -> Option<ProbeInfo> {
    parse_ffmpeg_probe_output(text).map(|(duration_secs, width, height, fps)| ProbeInfo {
        duration_secs,
        width,
        height,
        fps,
    })
}

fn probe_media(path: &std::path::Path) -> Option<ProbeInfo> {
    let mut cmd = crate::media::ffmpeg_command();
    cmd.arg("-hide_banner").arg("-i").arg(path);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    parse_ffmpeg_probe(&text)
}

fn kill_child(holder: &Arc<Mutex<Option<std::process::Child>>>) {
    let child_opt = lock_recover(holder).take();
    if let Some(mut c) = child_opt {
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub struct VideoPlaybackSession {
    local_path: PathBuf,
    ctx: eframe::egui::Context,
    status: PlayerBackendStatus,
    duration_secs: f64,
    fps: f64,
    decode_w: u32,
    decode_h: u32,
    frame_slot: Arc<Mutex<Option<eframe::egui::ColorImage>>>,
    state: Arc<Mutex<SharedState>>,
    audio_flags: Arc<AudioFlags>,
    playing_flag: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    decode_child: Arc<Mutex<Option<std::process::Child>>>,
    audio_child: Arc<Mutex<Option<std::process::Child>>>,
    decode_thread: Option<std::thread::JoinHandle<()>>,
    audio_thread: Option<std::thread::JoinHandle<()>>,
}

impl VideoPlaybackSession {
    pub fn open(
        local_path: PathBuf,
        start_secs: f64,
        max_edge: u32,
        muted: bool,
        volume: f32,
        ctx: eframe::egui::Context,
    ) -> Self {
        let mut session = Self {
            local_path,
            ctx,
            status: PlayerBackendStatus::Error("not opened".to_string()),
            duration_secs: 0.0,
            fps: 30.0,
            decode_w: 2,
            decode_h: 2,
            frame_slot: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(SharedState {
                playing: false,
                ended: false,
                position_secs: 0.0,
            })),
            audio_flags: Arc::new(AudioFlags {
                muted: AtomicBool::new(muted),
                volume_bits: AtomicU32::new(sanitize_volume(volume).to_bits()),
            }),
            playing_flag: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            decode_child: Arc::new(Mutex::new(None)),
            audio_child: Arc::new(Mutex::new(None)),
            decode_thread: None,
            audio_thread: None,
        };
        if crate::media::resolve_ffmpeg_exe().is_none() {
            session.status = PlayerBackendStatus::MissingFfmpeg;
            return session;
        }
        let probe = match probe_media(&session.local_path) {
            Some(p) => p,
            None => {
                session.status = PlayerBackendStatus::Error("probe failed".to_string());
                return session;
            }
        };
        session.duration_secs = probe.duration_secs;
        session.fps = probe.fps;
        let (dw, dh) = target_decode_dimensions(probe.width, probe.height, max_edge);
        session.decode_w = dw;
        session.decode_h = dh;
        let start = clamp_seek_secs(start_secs, probe.duration_secs);
        {
            let mut st = lock_recover(&session.state);
            st.playing = true;
            session.playing_flag.store(true, Ordering::Relaxed);
            st.position_secs = start;
        }
        session.status = PlayerBackendStatus::Ready;
        session.spawn_decode(start);
        session.spawn_audio(start);
        session
    }

    fn spawn_decode(&mut self, start_secs: f64) {
        self.stop.store(false, Ordering::SeqCst);
        let holder = Arc::clone(&self.decode_child);
        let slot = Arc::clone(&self.frame_slot);
        let state = Arc::clone(&self.state);
        let stop = Arc::clone(&self.stop);
        let ctx = self.ctx.clone();
        let (w, h) = (self.decode_w, self.decode_h);
        let fps = self.fps;
        let mut cmd = crate::media::ffmpeg_command();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{start_secs:.3}"),
            "-i",
        ])
        .arg(&self.local_path)
        .args([
            "-vf",
            &format!("scale={w}:{h}"),
            "-r",
            &format!("{fps}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                let mut st = lock_recover(&state);
                st.playing = false;
                st.ended = true;
                return;
            }
        };
        let mut stdout = match child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        };
        *lock_recover(&holder) = Some(child);
        self.decode_thread = Some(std::thread::spawn(move || {
            let frame_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            if frame_bytes == 0 {
                return;
            }
            let mut buf = vec![0u8; frame_bytes];
            let interval = Duration::from_secs_f64(1.0 / fps);
            let mut anchor = Instant::now();
            let mut frames: u64 = 0;
            let mut pos_base = start_secs;
            loop {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let playing = lock_recover(&state).playing;
                if !playing {
                    pos_base = lock_recover(&state).position_secs;
                    anchor = Instant::now();
                    frames = 0;
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                match stdout.read_exact(&mut buf) {
                    Ok(()) => {}
                    Err(_) => {
                        let mut st = lock_recover(&state);
                        st.playing = false;
                        st.ended = true;
                        break;
                    }
                }
                frames += 1;
                let img = eframe::egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    &buf,
                );
                *lock_recover(&slot) = Some(img);
                {
                    let mut st = lock_recover(&state);
                    if !st.ended {
                        st.position_secs = pos_base + frames as f64 / fps;
                    }
                }
                ctx.request_repaint();
                let step = interval.checked_mul(frames as u32).unwrap_or(interval);
                let target = anchor + step;
                let now = Instant::now();
                if target > now {
                    std::thread::sleep(target - now);
                }
            }
        }));
    }

    fn spawn_audio(&mut self, start_secs: f64) {
        let is_playing = lock_recover(&self.state).playing;
        self.playing_flag.store(is_playing, Ordering::Relaxed);
        let holder = Arc::clone(&self.audio_child);
        let stop = Arc::clone(&self.stop);
        let flags = Arc::clone(&self.audio_flags);
        let playing = Arc::clone(&self.playing_flag);
        let sample_rate = cpal::default_host()
            .default_output_device()
            .and_then(|d| d.default_output_config().ok())
            .map(|c| c.sample_rate().0)
            .filter(|&r| r > 0)
            .unwrap_or(48000);
        let mut cmd = crate::media::ffmpeg_command();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{start_secs:.3}"),
            "-i",
        ])
        .arg(&self.local_path)
        .args([
            "-vn",
            "-f",
            "f32le",
            "-ac",
            "2",
            "-ar",
            &sample_rate.to_string(),
            "pipe:1",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => return,
        };
        let mut stdout = match child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        };
        *lock_recover(&holder) = Some(child);
        self.audio_thread = Some(std::thread::spawn(move || {
            let buffer = Arc::new(Mutex::new(VecDeque::<f32>::new()));
            let stream = build_audio_stream(
                Arc::clone(&buffer),
                Arc::clone(&flags),
                Arc::clone(&playing),
            );
            if let Some(s) = &stream {
                let _ = s.play();
            }
            let mut chunk = [0u8; 8192];
            loop {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if !playing.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                {
                    let len = lock_recover(&buffer).len();
                    if len >= 96_000 {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                }
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut samples: Vec<f32> = Vec::with_capacity(n / 4);
                        for pair in chunk[..n].chunks_exact(4) {
                            samples.push(f32::from_le_bytes([
                                pair[0], pair[1], pair[2], pair[3],
                            ]));
                        }
                        if samples.is_empty() {
                            continue;
                        }
                        lock_recover(&buffer).extend(samples);
                    }
                }
            }
            drop(stream);
        }));
    }

    fn stop_threads(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        kill_child(&self.decode_child);
        kill_child(&self.audio_child);
        if let Some(t) = self.decode_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.audio_thread.take() {
            let _ = t.join();
        }
    }

    pub fn poll_frame(&mut self) -> Option<eframe::egui::ColorImage> {
        lock_recover(&self.frame_slot).take()
    }

    pub fn snapshot(&self) -> VideoPlaybackSnapshot {
        let (playing, position_secs, ended) = {
            let st = lock_recover(&self.state);
            (st.playing, st.position_secs, st.ended)
        };
        VideoPlaybackSnapshot {
            playing,
            position_secs,
            duration_secs: self.duration_secs,
            muted: self.audio_flags.muted.load(Ordering::Relaxed),
            volume: self.audio_flags.volume(),
            ended,
            backend: self.status.clone(),
        }
    }

    pub fn play(&mut self) {
        if self.status != PlayerBackendStatus::Ready {
            return;
        }
        let ended = lock_recover(&self.state).ended;
        if ended {
            self.seek(0.0);
        }
        if self.decode_thread.is_none() {
            let pos = lock_recover(&self.state).position_secs;
            self.spawn_decode(pos);
            self.spawn_audio(pos);
        }
        lock_recover(&self.state).playing = true;
        self.playing_flag.store(true, Ordering::Relaxed);
    }

    pub fn pause(&mut self) {
        lock_recover(&self.state).playing = false;
        self.playing_flag.store(false, Ordering::Relaxed);
    }

    pub fn toggle_play_pause(&mut self) {
        if lock_recover(&self.state).playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn seek(&mut self, secs: f64) {
        if self.status != PlayerBackendStatus::Ready {
            return;
        }
        let target = clamp_seek_secs(secs, self.duration_secs);
        self.stop_threads();
        {
            let mut st = lock_recover(&self.state);
            st.position_secs = target;
            st.ended = false;
            self.playing_flag.store(st.playing, Ordering::Relaxed);
        }
        *lock_recover(&self.frame_slot) = None;
        self.spawn_decode(target);
        self.spawn_audio(target);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.audio_flags.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.audio_flags
            .volume_bits
            .store(sanitize_volume(volume).to_bits(), Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop_threads();
        lock_recover(&self.state).playing = false;
        self.playing_flag.store(false, Ordering::Relaxed);
    }
}

impl Drop for VideoPlaybackSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_audio_stream(
    buffer: Arc<Mutex<VecDeque<f32>>>,
    flags: Arc<AudioFlags>,
    playing: Arc<AtomicBool>,
) -> Option<cpal::Stream> {
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let cfg = device.default_output_config().ok()?;
    let channels = cfg.channels() as usize;
    if channels == 0 {
        return None;
    }
    let stream_cfg: cpal::StreamConfig = cfg.into();
    let stream = device
        .build_output_stream(
            &stream_cfg,
            move |data: &mut [f32], _| {
                if !playing.load(Ordering::Relaxed) {
                    data.fill(0.0);
                    return;
                }
                let vol = if flags.muted.load(Ordering::Relaxed) {
                    0.0
                } else {
                    flags.volume()
                };
                let mut guard = lock_recover(&buffer);
                for frame in data.chunks_mut(channels) {
                    let first = guard.pop_front();
                    let second = guard.pop_front();
                    let left = first.unwrap_or(0.0);
                    let right = second.unwrap_or(left);
                    for (i, s) in frame.iter_mut().enumerate() {
                        *s = (if i % 2 == 1 { right } else { left }) * vol;
                    }
                }
            },
            |_| {},
            None,
        )
        .ok()?;
    Some(stream)
}
