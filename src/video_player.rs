use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerBackendStatus {
    Ready,
    MissingFfmpeg,
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoQualityPreset {
    Auto,
    P360,
    P480,
    P720,
    P1080,
}

impl VideoQualityPreset {
    pub fn max_edge(self) -> u32 {
        match self {
            Self::P360 => 640,
            Self::P480 => 854,
            Self::P720 => 1280,
            Self::P1080 => 1920,
            Self::Auto => recommended_max_edge_for_kbps(estimated_network_bandwidth_kbps()),
        }
    }

    pub fn height_label(self) -> &'static str {
        match self {
            Self::P360 => "360p",
            Self::P480 => "480p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::Auto => "Auto",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::P1080,
            Self::P1080 => Self::P720,
            Self::P720 => Self::P480,
            Self::P480 => Self::P360,
            Self::P360 => Self::Auto,
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Auto => 0,
            Self::P360 => 1,
            Self::P480 => 2,
            Self::P720 => 3,
            Self::P1080 => 4,
        }
    }

    fn from_code(code: u32) -> Self {
        match code {
            1 => Self::P360,
            2 => Self::P480,
            3 => Self::P720,
            4 => Self::P1080,
            _ => Self::Auto,
        }
    }
}

static NETWORK_BANDWIDTH_KBPS_BITS: AtomicU64 = AtomicU64::new(0);

pub fn record_network_bandwidth_kbps(sample_kbps: f64) {
    if !sample_kbps.is_finite() || sample_kbps <= 0.0 {
        return;
    }
    let prev = f64::from_bits(NETWORK_BANDWIDTH_KBPS_BITS.load(Ordering::Relaxed));
    let next = 0.35 * sample_kbps + 0.65 * prev;
    NETWORK_BANDWIDTH_KBPS_BITS.store(next.to_bits(), Ordering::Relaxed);
}

pub fn estimated_network_bandwidth_kbps() -> f64 {
    let raw = f64::from_bits(NETWORK_BANDWIDTH_KBPS_BITS.load(Ordering::Relaxed));
    if raw.is_finite() && raw > 0.0 {
        raw
    } else {
        0.0
    }
}

pub fn recommended_quality_for_kbps(kbps: f64) -> VideoQualityPreset {
    if !kbps.is_finite() || kbps <= 0.0 {
        VideoQualityPreset::P720
    } else if kbps < 1_200.0 {
        VideoQualityPreset::P360
    } else if kbps < 3_000.0 {
        VideoQualityPreset::P480
    } else if kbps < 6_500.0 {
        VideoQualityPreset::P720
    } else {
        VideoQualityPreset::P1080
    }
}

pub fn recommended_max_edge_for_kbps(kbps: f64) -> u32 {
    recommended_quality_for_kbps(kbps).max_edge()
}

pub fn update_auto_abr_hysteresis(
    currently_downgraded: bool,
    rendered_fps: f32,
    low_secs: f32,
    high_secs: f32,
) -> bool {
    if currently_downgraded {
        !(rendered_fps >= 24.0 && high_secs >= 5.0)
    } else {
        rendered_fps > 0.0 && rendered_fps < 14.0 && low_secs >= 2.0
    }
}

#[cfg(target_os = "windows")]
fn update_auto_abr_state(
    preset_code: u32,
    rendered_fps: f32,
    auto_downgraded: &mut bool,
    low_fps_since: &mut Option<Instant>,
    high_fps_since: &mut Option<Instant>,
    now: Instant,
) {
    if VideoQualityPreset::from_code(preset_code) != VideoQualityPreset::Auto {
        *auto_downgraded = false;
        *low_fps_since = None;
        *high_fps_since = None;
        return;
    }
    if !*auto_downgraded {
        *high_fps_since = None;
        if rendered_fps > 0.0 && rendered_fps < 14.0 {
            let since = *low_fps_since.get_or_insert(now);
            let secs = now.saturating_duration_since(since).as_secs_f32();
            if update_auto_abr_hysteresis(false, rendered_fps, secs, 0.0) {
                *auto_downgraded = true;
                *low_fps_since = None;
            }
        } else {
            *low_fps_since = None;
        }
    } else {
        *low_fps_since = None;
        if rendered_fps >= 24.0 {
            let since = *high_fps_since.get_or_insert(now);
            let secs = now.saturating_duration_since(since).as_secs_f32();
            if !update_auto_abr_hysteresis(true, rendered_fps, 0.0, secs) {
                *auto_downgraded = false;
                *high_fps_since = None;
            }
        } else {
            *high_fps_since = None;
        }
    }
}

#[cfg(target_os = "windows")]
fn effective_decode_dims(
    src_w: u32,
    src_h: u32,
    rotation_deg: u32,
    preset_code: u32,
    session_max_edge: u32,
    auto_downgraded: bool,
) -> (u32, u32) {
    let (eff_w, eff_h) = if rotation_deg == 90 || rotation_deg == 270 {
        (src_h, src_w)
    } else {
        (src_w, src_h)
    };
    let preset = VideoQualityPreset::from_code(preset_code);
    let target_edge = if preset == VideoQualityPreset::Auto {
        let cap = if session_max_edge > 0 {
            session_max_edge
        } else {
            1920
        };
        let edge = preset.max_edge().min(cap);
        if auto_downgraded {
            edge.min(854)
        } else {
            edge
        }
    } else {
        preset.max_edge()
    };
    target_decode_dimensions(eff_w, eff_h, target_edge)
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
    pub playback_rate: f32,
    pub rendered_fps: f32,
    pub quality_preset: VideoQualityPreset,
    pub effective_quality_label: &'static str,
    pub network_mbps: f32,
    pub decode_ms: f32,
    pub pixel_format: &'static str,
}

pub fn bgra_stride_to_rgba(src: &[u8], width: usize, height: usize, stride: isize) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let row_bytes = width.saturating_mul(4);
    let abs_stride = stride.unsigned_abs();
    if abs_stride == 0 || row_bytes == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; row_bytes.saturating_mul(height)];
    for y in 0..height {
        let src_row = if stride < 0 {
            height - 1 - y
        } else {
            y
        };
        let src_off = src_row.saturating_mul(abs_stride);
        let dst_off = y.saturating_mul(row_bytes);
        if src_off.saturating_add(row_bytes) > src.len() {
            for x in 0..width {
                let s = src_off.saturating_add(x.saturating_mul(4));
                let d = dst_off.saturating_add(x.saturating_mul(4));
                if s.saturating_add(3) < src.len() {
                    out[d] = src[s + 2];
                    out[d + 1] = src[s + 1];
                    out[d + 2] = src[s];
                    out[d + 3] = 255;
                }
            }
        } else {
            for x in 0..width {
                let s = src_off + x * 4;
                let d = dst_off + x * 4;
                out[d] = src[s + 2];
                out[d + 1] = src[s + 1];
                out[d + 2] = src[s];
                out[d + 3] = 255;
            }
        }
    }
    out
}

pub fn format_hms_label(secs: f64) -> String {
    let total = if secs.is_finite() && secs > 0.0 {
        secs.round() as u64
    } else {
        0
    };
    let s = total % 60;
    let m = (total / 60) % 60;
    let h = total / 3600;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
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
    rendered_fps: f32,
    auto_downgraded: bool,
    last_decode_ms: f32,
    hw_nv12: bool,
}

fn record_rendered_frame(
    state: &Arc<Mutex<SharedState>>,
    window_start: &mut Instant,
    frame_count: &mut u32,
) {
    *frame_count = frame_count.saturating_add(1);
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(*window_start);
    if elapsed >= Duration::from_millis(500) {
        let fps = *frame_count as f32 / elapsed.as_secs_f32().max(0.001);
        lock_recover(state).rendered_fps = fps;
        *window_start = now;
        *frame_count = 0;
    }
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

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum BackendKind {
    MediaFoundation,
    Ffmpeg,
}

#[cfg(target_os = "windows")]
struct MfReaderSend(windows::Win32::Media::MediaFoundation::IMFSourceReader);

#[cfg(target_os = "windows")]
unsafe impl Send for MfReaderSend {}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum MfPixelFormat {
    Nv12,
    Rgb32,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct MfProbe {
    duration_secs: f64,
    width: u32,
    height: u32,
    fps: f64,
    stride: isize,
    rotation_deg: u32,
    video_stream_index: u32,
    audio_stream_index: Option<u32>,
    audio_rate: u32,
    audio_channels: u32,
    pixel_format: MfPixelFormat,
}

#[cfg(target_os = "windows")]
fn mf_u32_of(v: u64) -> u32 {
    (v & 0xFFFF_FFFF) as u32
}

#[cfg(target_os = "windows")]
fn mf_open_attempt(
    url: &windows::core::HSTRING,
    attrs: Option<&windows::Win32::Media::MediaFoundation::IMFAttributes>,
    subtype: &windows::core::GUID,
    pixel_format: MfPixelFormat,
) -> Option<(MfReaderSend, MfProbe)> {
    use windows::Win32::Media::MediaFoundation::{
        MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio,
        MFMediaType_Video, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
        MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_MT_VIDEO_ROTATION, MF_PD_DURATION, MF_SOURCE_READER_ALL_STREAMS,
        MF_SOURCE_READER_MEDIASOURCE,
    };
    let reader = unsafe { MFCreateSourceReaderFromURL(url, attrs) }.ok()?;

    let mut video_stream_index: Option<u32> = None;
    let mut audio_stream_index: Option<u32> = None;
    let mut native_video_mt = None;
    for stream_idx in 0..16u32 {
        let Ok(mt) = (unsafe { reader.GetNativeMediaType(stream_idx, 0) }) else {
            break;
        };
        if let Ok(major) = unsafe { mt.GetMajorType() } {
            if major == MFMediaType_Video && video_stream_index.is_none() {
                video_stream_index = Some(stream_idx);
                native_video_mt = Some(mt);
            } else if major == MFMediaType_Audio && audio_stream_index.is_none() {
                audio_stream_index = Some(stream_idx);
            }
        }
    }
    let vstream = video_stream_index?;

    let native_rotation = native_video_mt
        .as_ref()
        .and_then(|mt| unsafe { mt.GetUINT32(&MF_MT_VIDEO_ROTATION) }.ok());

    let _ = unsafe { reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false) };
    let _ = unsafe { reader.SetStreamSelection(vstream, true) };
    if let Some(astream) = audio_stream_index {
        let _ = unsafe { reader.SetStreamSelection(astream, true) };
    }

    let out_vmt = unsafe { MFCreateMediaType() }.ok()?;
    let _ = unsafe { out_vmt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video) };
    let _ = unsafe { out_vmt.SetGUID(&MF_MT_SUBTYPE, subtype) };
    unsafe { reader.SetCurrentMediaType(vstream, None, &out_vmt) }.ok()?;

    let cur = unsafe { reader.GetCurrentMediaType(vstream) }.ok()?;
    let rotation_raw = native_rotation
        .or_else(|| unsafe { cur.GetUINT32(&MF_MT_VIDEO_ROTATION) }.ok())
        .unwrap_or(0);
    let rotation_mod = rotation_raw % 360;
    let rotation_deg = if (45..135).contains(&rotation_mod) {
        90
    } else if (135..225).contains(&rotation_mod) {
        180
    } else if (225..315).contains(&rotation_mod) {
        270
    } else {
        0
    };
    let frame = unsafe { cur.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
    let width = mf_u32_of(frame >> 32);
    let height = mf_u32_of(frame);
    if width == 0 || height == 0 {
        return None;
    }
    let fps_num = unsafe { cur.GetUINT64(&MF_MT_FRAME_RATE) }.unwrap_or(0);
    let fps_den = mf_u32_of(fps_num).max(1) as f64;
    let fps = if fps_den > 0.0 {
        (mf_u32_of(fps_num >> 32) as f64) / fps_den
    } else {
        0.0
    };
    let fallback_stride = match pixel_format {
        MfPixelFormat::Nv12 => width as isize,
        MfPixelFormat::Rgb32 => width.saturating_mul(4) as isize,
    };
    let stride_i = unsafe { cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|v| (v as i32) as isize)
        .unwrap_or(fallback_stride);
    let stride = if stride_i == 0 {
        fallback_stride
    } else {
        stride_i
    };
    let duration_secs = unsafe {
        reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    }
    .ok()
    .and_then(|pv| {
        let vt = unsafe { pv.Anonymous.Anonymous.vt };
        if vt == windows::Win32::System::Variant::VT_I8 {
            Some((unsafe { pv.Anonymous.Anonymous.Anonymous.hVal }.max(0) as f64) / 10_000_000.0)
        } else if vt == windows::Win32::System::Variant::VT_UI8 {
            Some((unsafe { pv.Anonymous.Anonymous.Anonymous.uhVal } as f64) / 10_000_000.0)
        } else {
            None
        }
    })
    .unwrap_or(0.0);

    let mut audio_rate = 0u32;
    let mut audio_channels = 2u32;
    let mut active_audio_stream = None;
    if let Some(astream) = audio_stream_index {
        if let Ok(out_amt) = unsafe { MFCreateMediaType() } {
            let _ = unsafe { out_amt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio) };
            let _ = unsafe { out_amt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float) };
            if unsafe { reader.SetCurrentMediaType(astream, None, &out_amt) }.is_ok() {
                if let Ok(cmt) = unsafe { reader.GetCurrentMediaType(astream) } {
                    audio_rate = unsafe { cmt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) }.unwrap_or(0);
                    audio_channels = unsafe { cmt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) }
                        .unwrap_or(2)
                        .max(1);
                    if audio_rate > 0 {
                        active_audio_stream = Some(astream);
                    }
                }
            }
        }
        if active_audio_stream.is_none() {
            let _ = unsafe { reader.SetStreamSelection(astream, false) };
        }
    }
    Some((
        MfReaderSend(reader),
        MfProbe {
            duration_secs,
            width,
            height,
            fps: sanitize_fps(fps),
            stride,
            rotation_deg,
            video_stream_index: vstream,
            audio_stream_index: active_audio_stream,
            audio_rate,
            audio_channels,
            pixel_format,
        },
    ))
}

#[cfg(target_os = "windows")]
fn open_mf_reader(path: &std::path::Path) -> Option<(MfReaderSend, MfProbe)> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::{
        IMFAttributes, MFCreateAttributes, MFVideoFormat_NV12, MFVideoFormat_RGB32,
        MF_LOW_LATENCY, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
        MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    };
    let url = HSTRING::from(path.as_os_str());
    let make_attrs = |enable_video_processing: bool| -> Option<IMFAttributes> {
        let mut attrs: Option<IMFAttributes> = None;
        unsafe {
            let _ = MFCreateAttributes(&mut attrs, 3);
        }
        let a = attrs?;
        unsafe {
            let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            if enable_video_processing {
                let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            }
        }
        Some(a)
    };
    if let Some(attrs) = make_attrs(false) {
        if let Some(opened) =
            mf_open_attempt(&url, Some(&attrs), &MFVideoFormat_NV12, MfPixelFormat::Nv12)
        {
            return Some(opened);
        }
    }
    if let Some(attrs) = make_attrs(true) {
        if let Some(opened) =
            mf_open_attempt(&url, Some(&attrs), &MFVideoFormat_RGB32, MfPixelFormat::Rgb32)
        {
            return Some(opened);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn mf_sample_to_color_image(
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
    sw: usize,
    sh: usize,
    stride: isize,
    pixel_format: MfPixelFormat,
    dw: usize,
    dh: usize,
    rotation_deg: u32,
) -> Option<eframe::egui::ColorImage> {
    use windows::Win32::Media::MediaFoundation::IMFMediaBuffer;
    let buf: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut max_len: u32 = 0;
    let mut cur_len: u32 = 0;
    unsafe {
        buf.Lock(&mut ptr, Some(&mut max_len), Some(&mut cur_len)).ok()?;
    }
    let len = cur_len as usize;
    let img = if ptr.is_null() || len == 0 {
        None
    } else {
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        match pixel_format {
            MfPixelFormat::Nv12 => {
                let stride_u = stride.unsigned_abs().max(sw);
                let plane = stride_u.saturating_mul(sh);
                let uv_offset = if stride_u > 0
                    && len >= plane.saturating_mul(3) / 2
                {
                    let aligned_h = len
                        .saturating_mul(2)
                        .checked_div(stride_u.saturating_mul(3))
                        .unwrap_or(0);
                    if aligned_h >= sh
                        && aligned_h <= sh.saturating_add(64)
                        && aligned_h % 2 == 0
                    {
                        stride_u.saturating_mul(aligned_h)
                    } else {
                        plane
                    }
                } else {
                    plane
                };
                let (out_w, out_h, rgba) =
                    ctdozlite_native_video_codec::nv12_stride_to_rgba_rotated(
                        slice,
                        sw,
                        sh,
                        stride_u,
                        uv_offset,
                        dw,
                        dh,
                        rotation_deg,
                    );
                Some(eframe::egui::ColorImage::from_rgba_unmultiplied(
                    [out_w, out_h],
                    &rgba,
                ))
            }
            MfPixelFormat::Rgb32 => Some(bgra_stride_to_color_image_rotated(
                slice,
                sw,
                sh,
                stride,
                dw,
                dh,
                rotation_deg,
            )),
        }
    };
    let _ = unsafe { buf.Unlock() };
    let _ = max_len;
    img
}

pub fn bgra_stride_to_color_image(
    src: &[u8],
    sw: usize,
    sh: usize,
    stride: isize,
    dw: usize,
    dh: usize,
) -> eframe::egui::ColorImage {
    bgra_stride_to_color_image_rotated(src, sw, sh, stride, dw, dh, 0)
}

pub fn bgra_stride_to_color_image_rotated(
    src: &[u8],
    sw: usize,
    sh: usize,
    stride: isize,
    dw: usize,
    dh: usize,
    rotation_deg: u32,
) -> eframe::egui::ColorImage {
    let (out_w, out_h, rgba) = ctdozlite_native_video_codec::bgra_stride_to_rgba_rotated(
        src,
        sw,
        sh,
        stride,
        dw,
        dh,
        rotation_deg,
    );
    eframe::egui::ColorImage::from_rgba_unmultiplied([out_w, out_h], &rgba)
}

#[cfg(target_os = "windows")]
fn mf_sample_bytes(
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
) -> Option<Vec<u8>> {
    use windows::Win32::Media::MediaFoundation::IMFMediaBuffer;
    let buf: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut max_len: u32 = 0;
    let mut cur_len: u32 = 0;
    unsafe {
        buf.Lock(&mut ptr, Some(&mut max_len), Some(&mut cur_len)).ok()?;
    }
    let len = cur_len as usize;
    let out = if ptr.is_null() || len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
    };
    let _ = unsafe { buf.Unlock() };
    let _ = max_len;
    Some(out)
}

#[cfg(target_os = "windows")]
fn mf_apply_seek(reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader, secs: f64) {
    use windows::core::GUID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    let hns = if secs.is_finite() && secs > 0.0 {
        (secs * 10_000_000.0).round() as i64
    } else {
        0i64
    };
    let pv = PROPVARIANT::from(hns);
    let guid_null = GUID::zeroed();
    let _ = unsafe { reader.SetCurrentPosition(&guid_null, &pv) };
}

pub fn normalize_pcm_to_stereo(input: &[f32], channels: u32) -> Vec<f32> {
    let ch = channels as usize;
    if ch == 0 || input.is_empty() {
        return Vec::new();
    }
    if ch == 2 {
        return input.to_vec();
    }
    if ch == 1 {
        let mut out = Vec::with_capacity(input.len().saturating_mul(2));
        for &s in input {
            out.push(s);
            out.push(s);
        }
        return out;
    }
    let frames = input.len() / ch;
    let mut out = Vec::with_capacity(frames.saturating_mul(2));
    for frame in input.chunks_exact(ch) {
        out.push(frame[0]);
        out.push(frame[1]);
    }
    out
}

fn resample_linear_stereo(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if src_rate == 0 || dst_rate == 0 || input.is_empty() {
        return input.to_vec();
    }
    let frames_in = input.len() / 2;
    if frames_in == 0 {
        return Vec::new();
    }
    let frames_out = ((frames_in as u64).saturating_mul(dst_rate as u64)
        / src_rate as u64)
        .max(1) as usize;
    let mut out: Vec<f32> = Vec::with_capacity(frames_out.saturating_mul(2));
    for i in 0..frames_out {
        let pos = i as f64 * src_rate as f64 / dst_rate as f64;
        let i0 = pos.floor() as usize;
        let frac = (pos - i0 as f64) as f32;
        let i1 = (i0 + 1).min(frames_in - 1);
        let l0 = input[i0 * 2];
        let r0 = input[i0 * 2 + 1];
        let l1 = input[i1 * 2];
        let r1 = input[i1 * 2 + 1];
        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
    }
    out
}

pub struct VideoPlaybackSession {
    local_path: PathBuf,
    ctx: eframe::egui::Context,
    status: PlayerBackendStatus,
    duration_secs: f64,
    fps: f64,
    decode_w: u32,
    decode_h: u32,
    #[cfg(target_os = "windows")]
    max_edge: u32,
    frame_slot: Arc<Mutex<Option<eframe::egui::ColorImage>>>,
    state: Arc<Mutex<SharedState>>,
    playback_rate_bits: Arc<AtomicU32>,
    quality_preset_code: Arc<AtomicU32>,
    audio_flags: Arc<AudioFlags>,
    playing_flag: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    decode_child: Arc<Mutex<Option<std::process::Child>>>,
    audio_child: Arc<Mutex<Option<std::process::Child>>>,
    decode_thread: Option<std::thread::JoinHandle<()>>,
    audio_thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "windows")]
    backend: BackendKind,
    #[cfg(target_os = "windows")]
    mf_seek_req: Arc<Mutex<Option<f64>>>,
    #[cfg(target_os = "windows")]
    mf_thread: Option<std::thread::JoinHandle<()>>,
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
            #[cfg(target_os = "windows")]
            max_edge,
            frame_slot: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(SharedState {
                playing: false,
                ended: false,
                position_secs: 0.0,
                rendered_fps: 0.0,
                auto_downgraded: false,
                last_decode_ms: 0.0,
                hw_nv12: false,
            })),
            playback_rate_bits: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            quality_preset_code: Arc::new(AtomicU32::new(VideoQualityPreset::Auto.code())),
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
            #[cfg(target_os = "windows")]
            backend: BackendKind::Ffmpeg,
            #[cfg(target_os = "windows")]
            mf_seek_req: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "windows")]
            mf_thread: None,
        };
        #[cfg(target_os = "windows")]
        {
            if let Some(probe) = session.spawn_mf_thread(start_secs) {
                session.duration_secs = probe.duration_secs;
                session.fps = probe.fps;
                let (dw, dh) = if probe.rotation_deg == 90 || probe.rotation_deg == 270 {
                    target_decode_dimensions(probe.height, probe.width, max_edge)
                } else {
                    target_decode_dimensions(probe.width, probe.height, max_edge)
                };
                session.decode_w = dw;
                session.decode_h = dh;
                let start = clamp_seek_secs(start_secs, session.duration_secs);
                {
                    let mut st = lock_recover(&session.state);
                    st.playing = true;
                    session.playing_flag.store(true, Ordering::Relaxed);
                    st.position_secs = start;
                }
                session.backend = BackendKind::MediaFoundation;
                session.status = PlayerBackendStatus::Ready;
                return session;
            }
            session.mf_thread.take();
        }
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

    #[cfg(target_os = "windows")]
    fn spawn_mf_thread(&mut self, start_secs: f64) -> Option<MfProbe> {
        use windows::Win32::Media::MediaFoundation::{
            MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ANY_STREAM,
        };
        let path_buf = self.local_path.clone();
        let fps = self.fps;
        let max_edge = self.max_edge;
        let slot = Arc::clone(&self.frame_slot);
        let state = Arc::clone(&self.state);
        let stop = Arc::clone(&self.stop);
        let playing_flag = Arc::clone(&self.playing_flag);
        let seek_slot = Arc::clone(&self.mf_seek_req);
        let playback_rate = Arc::clone(&self.playback_rate_bits);
        let quality_preset_code = Arc::clone(&self.quality_preset_code);
        let audio_flags = Arc::clone(&self.audio_flags);
        let ctx = self.ctx.clone();
        self.stop.store(false, Ordering::SeqCst);
        *lock_recover(&seek_slot) = None;
        let (probe_tx, probe_rx) = std::sync::mpsc::sync_channel::<Option<MfProbe>>(1);
        self.mf_thread = Some(std::thread::spawn(move || {
            use windows::Win32::Media::MediaFoundation::{
                MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
            };
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_ok = hr.is_ok();
            let _ = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
            let opened = open_mf_reader(&path_buf);
            let Some((reader_wrap, probe)) = opened else {
                let _ = probe_tx.send(None);
                let _ = unsafe { MFShutdown() };
                if com_ok {
                    unsafe { CoUninitialize() };
                }
                return;
            };
            let reader = reader_wrap.0;
            let start = clamp_seek_secs(start_secs, probe.duration_secs);
            *lock_recover(&seek_slot) = if start > 0.0 { Some(start) } else { None };
            {
                let mut st = lock_recover(&state);
                st.hw_nv12 = probe.pixel_format == MfPixelFormat::Nv12;
                st.last_decode_ms = 0.0;
                st.auto_downgraded = false;
            }
            let _ = probe_tx.send(Some(probe));
            {
                let audio_buffer = Arc::new(Mutex::new(VecDeque::<f32>::new()));
                let stream = build_audio_stream(
                    Arc::clone(&audio_buffer),
                    Arc::clone(&audio_flags),
                    Arc::clone(&playing_flag),
                );
                if let Some(s) = &stream {
                    let _ = s.play();
                }
                let device_rate = cpal::default_host()
                    .default_output_device()
                    .and_then(|d| {
                        use cpal::traits::DeviceTrait;
                        d.default_output_config().ok()
                    })
                    .map(|c| c.sample_rate().0)
                    .filter(|&r| r > 0)
                    .unwrap_or(48000);
                let src_rate = if probe.audio_rate > 0 {
                    probe.audio_rate
                } else {
                    device_rate
                };
                let mut anchor = Instant::now();
                let mut anchor_pos = start;
                let mut last_frame_pos = start;
                let mut was_playing = false;
                let mut consecutive_skips: u32 = 0;
                let mut fps_window_start = Instant::now();
                let mut fps_frames: u32 = 0;
                let mut auto_downgraded = false;
                let mut low_fps_since: Option<Instant> = None;
                let mut high_fps_since: Option<Instant> = None;

                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    {
                        let st = lock_recover(&state);
                        let playing_now = st.playing && !st.ended;
                        let fps_now = st.rendered_fps;
                        drop(st);
                        if playing_now {
                            update_auto_abr_state(
                                quality_preset_code.load(Ordering::Relaxed),
                                fps_now,
                                &mut auto_downgraded,
                                &mut low_fps_since,
                                &mut high_fps_since,
                                Instant::now(),
                            );
                        } else {
                            low_fps_since = None;
                            high_fps_since = None;
                        }
                        lock_recover(&state).auto_downgraded = auto_downgraded;
                    }
                    let seek_req = lock_recover(&seek_slot).take();
                    if let Some(s) = seek_req {
                        mf_apply_seek(&reader, s);
                        lock_recover(&audio_buffer).clear();
                        anchor = Instant::now();
                        anchor_pos = s;
                        last_frame_pos = s;
                        consecutive_skips = 0;
                        fps_window_start = Instant::now();
                        fps_frames = 0;
                        {
                            let mut st = lock_recover(&state);
                            st.position_secs = s;
                            st.ended = false;
                            st.rendered_fps = 0.0;
                        }
                        let mut preview_sample: Option<
                            windows::Win32::Media::MediaFoundation::IMFSample,
                        > = None;
                        let mut preview_ts: i64 = -1;
                        for _ in 0..12 {
                            if stop.load(Ordering::Relaxed)
                                || lock_recover(&seek_slot).is_some()
                            {
                                preview_sample = None;
                                break;
                            }
                            let mut p_actual: u32 = 0;
                            let mut p_flags: u32 = 0;
                            let mut p_ts: i64 = 0;
                            let mut p_sample: Option<
                                windows::Win32::Media::MediaFoundation::IMFSample,
                            > = None;
                            let p_res = unsafe {
                                reader.ReadSample(
                                    probe.video_stream_index,
                                    0,
                                    Some(&mut p_actual),
                                    Some(&mut p_flags),
                                    Some(&mut p_ts),
                                    Some(&mut p_sample),
                                )
                            };
                            if p_res.is_err() {
                                break;
                            }
                            if let Some(smp) = p_sample {
                                preview_sample = Some(smp);
                                preview_ts = p_ts;
                                if p_flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                                    break;
                                }
                                let ts_secs = if p_ts >= 0 {
                                    p_ts as f64 / 10_000_000.0
                                } else {
                                    s
                                };
                                if ts_secs >= s - 0.15 {
                                    break;
                                }
                            } else if p_flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                                break;
                            } else {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                        }
                        if stop.load(Ordering::Relaxed) || lock_recover(&seek_slot).is_some() {
                            preview_sample = None;
                        }
                        if let Some(smp) = &preview_sample {
                            let (out_w, out_h) = effective_decode_dims(
                                probe.width,
                                probe.height,
                                probe.rotation_deg,
                                quality_preset_code.load(Ordering::Relaxed),
                                max_edge,
                                auto_downgraded,
                            );
                            let decode_start = Instant::now();
                            if let Some(img) = mf_sample_to_color_image(
                                smp,
                                probe.width as usize,
                                probe.height as usize,
                                probe.stride,
                                probe.pixel_format,
                                out_w as usize,
                                out_h as usize,
                                probe.rotation_deg,
                            ) {
                                let decode_ms =
                                    decode_start.elapsed().as_secs_f32() * 1000.0;
                                lock_recover(&state).last_decode_ms = decode_ms;
                                *lock_recover(&slot) = Some(img);
                                let preview_pos = if preview_ts >= 0 {
                                    preview_ts as f64 / 10_000_000.0
                                } else {
                                    s
                                };
                                last_frame_pos = preview_pos;
                                anchor_pos = preview_pos;
                                anchor = Instant::now();
                                let mut st = lock_recover(&state);
                                if !st.ended {
                                    st.position_secs = preview_pos;
                                }
                                drop(st);
                                ctx.request_repaint();
                            }
                        }
                    }
                    let is_playing = {
                        let st = lock_recover(&state);
                        st.playing && !st.ended
                    };
                    if !is_playing {
                        was_playing = false;
                        std::thread::sleep(Duration::from_millis(4));
                        continue;
                    }
                    if !was_playing {
                        anchor = Instant::now();
                        anchor_pos = last_frame_pos;
                        was_playing = true;
                    }
                    let audio_len = lock_recover(&audio_buffer).len();
                    let want_audio =
                        probe.audio_stream_index.is_some() && probe.audio_rate > 0 && audio_len < 32_000;
                    let mut actual: u32 = 0;
                    let mut flags: u32 = 0;
                    let mut ts: i64 = 0;
                    let mut sample: Option<windows::Win32::Media::MediaFoundation::IMFSample> =
                        None;
                    let stream_index = if want_audio {
                        MF_SOURCE_READER_ANY_STREAM.0 as u32
                    } else {
                        probe.video_stream_index
                    };
                    let res = unsafe {
                        reader.ReadSample(
                            stream_index,
                            0,
                            Some(&mut actual),
                            Some(&mut flags),
                            Some(&mut ts),
                            Some(&mut sample),
                        )
                    };
                    if res.is_err() {
                        let mut st = lock_recover(&state);
                        st.playing = false;
                        st.ended = true;
                        playing_flag.store(false, Ordering::Relaxed);
                        ctx.request_repaint();
                        continue;
                    }
                    let is_video = actual == probe.video_stream_index;
                    let is_audio = probe.audio_stream_index == Some(actual);
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        if is_video || !want_audio {
                            let mut st = lock_recover(&state);
                            st.playing = false;
                            st.ended = true;
                            playing_flag.store(false, Ordering::Relaxed);
                            ctx.request_repaint();
                            continue;
                        }
                    }
                    if let Some(smp) = &sample {
                        if is_video {
                            let frame_pos = if ts >= 0 {
                                ts as f64 / 10_000_000.0
                            } else {
                                last_frame_pos + 1.0 / fps.max(1.0)
                            };
                            last_frame_pos = frame_pos;
                            {
                                let mut st = lock_recover(&state);
                                if !st.ended {
                                    st.position_secs = frame_pos;
                                }
                            }
                            let media_delta = (frame_pos - anchor_pos).max(0.0);
                            let rate_raw = f32::from_bits(playback_rate.load(Ordering::Relaxed));
                            let rate = if rate_raw.is_finite() {
                                rate_raw.clamp(0.5, 2.0)
                            } else {
                                1.0
                            };
                            let effective_delta = media_delta / rate.max(0.5) as f64;
                            let now = Instant::now();
                            let target =
                                anchor + Duration::from_secs_f64(effective_delta.min(5.0));
                            let late_by = now.saturating_duration_since(target);
                            let skip_upload = media_delta > 0.0
                                && late_by > Duration::from_millis(65)
                                && consecutive_skips < 1;
                            if skip_upload {
                                consecutive_skips = consecutive_skips.saturating_add(1);
                            } else {
                                consecutive_skips = 0;
                                let (out_w, out_h) = effective_decode_dims(
                                    probe.width,
                                    probe.height,
                                    probe.rotation_deg,
                                    quality_preset_code.load(Ordering::Relaxed),
                                    max_edge,
                                    auto_downgraded,
                                );
                                let decode_start = Instant::now();
                                if let Some(img) = mf_sample_to_color_image(
                                    smp,
                                    probe.width as usize,
                                    probe.height as usize,
                                    probe.stride,
                                    probe.pixel_format,
                                    out_w as usize,
                                    out_h as usize,
                                    probe.rotation_deg,
                                ) {
                                    let decode_ms =
                                        decode_start.elapsed().as_secs_f32() * 1000.0;
                                    lock_recover(&state).last_decode_ms = decode_ms;
                                    *lock_recover(&slot) = Some(img);
                                    record_rendered_frame(
                                        &state,
                                        &mut fps_window_start,
                                        &mut fps_frames,
                                    );
                                    ctx.request_repaint();
                                }
                            }
                            if media_delta > 0.0 && media_delta < 5.0 {
                                if late_by > Duration::from_millis(200) {
                                    anchor = Instant::now();
                                    anchor_pos = frame_pos;
                                    consecutive_skips = 0;
                                } else {
                                    let now_after = Instant::now();
                                    if target > now_after {
                                        let mut remaining =
                                            target.saturating_duration_since(Instant::now());
                                        while !remaining.is_zero() {
                                            if stop.load(Ordering::Relaxed) {
                                                break;
                                            }
                                            if lock_recover(&seek_slot).is_some() {
                                                break;
                                            }
                                            let playing_now = {
                                                let st = lock_recover(&state);
                                                st.playing && !st.ended
                                            };
                                            if !playing_now {
                                                break;
                                            }
                                            if probe.audio_stream_index.is_some()
                                                && lock_recover(&audio_buffer).len() < 24_000
                                            {
                                                break;
                                            }
                                            std::thread::sleep(
                                                remaining.min(Duration::from_millis(4)),
                                            );
                                            remaining =
                                                target.saturating_duration_since(Instant::now());
                                        }
                                    }
                                }
                            } else if media_delta >= 5.0 {
                                anchor = Instant::now();
                                anchor_pos = frame_pos;
                                consecutive_skips = 0;
                            }
                        } else if is_audio {
                            if let Some(bytes) = mf_sample_bytes(smp) {
                                let mut vals: Vec<f32> = Vec::with_capacity(bytes.len() / 4);
                                for pair in bytes.chunks_exact(4) {
                                    vals.push(f32::from_le_bytes([
                                        pair[0], pair[1], pair[2], pair[3],
                                    ]));
                                }
                                let stereo = normalize_pcm_to_stereo(&vals, probe.audio_channels);
                                let resampled = if src_rate != device_rate && src_rate > 0 {
                                    resample_linear_stereo(&stereo, src_rate, device_rate)
                                } else {
                                    stereo
                                };
                                lock_recover(&audio_buffer).extend(resampled);
                            }
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
                drop(stream);
                drop(reader);
            }
            let _ = unsafe { MFShutdown() };
            if com_ok {
                unsafe { CoUninitialize() };
            }
        }));
        self.audio_thread = None;
        probe_rx.recv().ok().flatten()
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
            let mut fps_window_start = Instant::now();
            let mut fps_frames: u32 = 0;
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
                record_rendered_frame(&state, &mut fps_window_start, &mut fps_frames);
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
        #[cfg(target_os = "windows")]
        self.mf_thread.take();
    }

    pub fn poll_frame(&mut self) -> Option<eframe::egui::ColorImage> {
        lock_recover(&self.frame_slot).take()
    }

    pub fn snapshot(&self) -> VideoPlaybackSnapshot {
        let (playing, position_secs, ended, rendered_fps, auto_downgraded, decode_ms, hw_nv12) = {
            let st = lock_recover(&self.state);
            (
                st.playing,
                st.position_secs,
                st.ended,
                st.rendered_fps,
                st.auto_downgraded,
                st.last_decode_ms,
                st.hw_nv12,
            )
        };
        let rate_raw = f32::from_bits(self.playback_rate_bits.load(Ordering::Relaxed));
        let playback_rate = if rate_raw.is_finite() {
            rate_raw.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let quality_preset =
            VideoQualityPreset::from_code(self.quality_preset_code.load(Ordering::Relaxed));
        let est_kbps = estimated_network_bandwidth_kbps();
        let network_mbps = (est_kbps / 1000.0) as f32;
        let effective_quality_label = match quality_preset {
            VideoQualityPreset::Auto => {
                if auto_downgraded {
                    "480p"
                } else {
                    recommended_quality_for_kbps(est_kbps).height_label()
                }
            }
            other => other.height_label(),
        };
        VideoPlaybackSnapshot {
            playing,
            position_secs,
            duration_secs: self.duration_secs,
            muted: self.audio_flags.muted.load(Ordering::Relaxed),
            volume: self.audio_flags.volume(),
            ended,
            backend: self.status.clone(),
            playback_rate,
            rendered_fps,
            quality_preset,
            effective_quality_label,
            network_mbps,
            decode_ms,
            pixel_format: if hw_nv12 { "NV12" } else { "RGB32" },
        }
    }

    pub fn set_quality_preset(&mut self, preset: VideoQualityPreset) {
        self.quality_preset_code
            .store(preset.code(), Ordering::Relaxed);
    }

    pub fn play(&mut self) {
        if self.status != PlayerBackendStatus::Ready {
            return;
        }
        let ended = lock_recover(&self.state).ended;
        if ended {
            self.seek(0.0);
        }
        #[cfg(target_os = "windows")]
        let mf_active = self.backend == BackendKind::MediaFoundation;
        #[cfg(not(target_os = "windows"))]
        let mf_active = false;
        if mf_active {
            #[cfg(target_os = "windows")]
            if self.mf_thread.is_none() {
                let pos = lock_recover(&self.state).position_secs;
                let _ = self.spawn_mf_thread(pos);
            }
        } else if self.decode_thread.is_none() {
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
        #[cfg(target_os = "windows")]
        if self.backend == BackendKind::MediaFoundation {
            *lock_recover(&self.mf_seek_req) = Some(target);
            {
                let mut st = lock_recover(&self.state);
                st.position_secs = target;
                st.ended = false;
            }
            return;
        }
        self.stop_threads();
        {
            let mut st = lock_recover(&self.state);
            st.position_secs = target;
            st.ended = false;
            self.playing_flag.store(st.playing, Ordering::Relaxed);
        }
        self.spawn_decode(target);
        self.spawn_audio(target);
    }

    pub fn set_playback_rate(&mut self, rate: f32) {
        let clean = if rate.is_finite() {
            ((rate.clamp(0.5, 2.0) * 100.0).round() / 100.0).clamp(0.5, 2.0)
        } else {
            1.0
        };
        self.playback_rate_bits
            .store(clean.to_bits(), Ordering::Relaxed);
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
