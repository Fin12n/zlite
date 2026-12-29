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

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackendKind {
    #[cfg(target_os = "windows")]
    MediaFoundation,
    Ffmpeg,
}

#[cfg(target_os = "windows")]
struct MfReaderSend(windows::Win32::Media::MediaFoundation::IMFSourceReader);

#[cfg(target_os = "windows")]
unsafe impl Send for MfReaderSend {}

#[cfg(target_os = "windows")]
struct MfProbe {
    duration_secs: f64,
    width: u32,
    height: u32,
    fps: f64,
    stride: isize,
    video_stream_index: u32,
    audio_stream_index: Option<u32>,
    audio_rate: u32,
    audio_channels: u32,
}

#[cfg(target_os = "windows")]
fn mf_u32_of(v: u64) -> u32 {
    (v & 0xFFFF_FFFF) as u32
}

#[cfg(target_os = "windows")]
fn open_mf_reader(path: &std::path::Path) -> Option<(MfReaderSend, MfProbe)> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::{
        IMFAttributes, MFAudioFormat_Float, MFCreateAttributes, MFCreateMediaType,
        MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_RGB32,
        MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
        MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_MEDIASOURCE,
    };
    let url = HSTRING::from(path.as_os_str());
    let mut attrs: Option<IMFAttributes> = None;
    unsafe {
        let _ = MFCreateAttributes(&mut attrs, 1);
    }
    if let Some(a) = &attrs {
        let _ = unsafe { a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) };
    }
    let reader = unsafe { MFCreateSourceReaderFromURL(&url, attrs.as_ref()) }.ok()?;

    let mut video_stream_index: Option<u32> = None;
    let mut audio_stream_index: Option<u32> = None;
    for stream_idx in 0..16u32 {
        let Ok(mt) = (unsafe { reader.GetNativeMediaType(stream_idx, 0) }) else {
            break;
        };
        if let Ok(major) = unsafe { mt.GetMajorType() } {
            if major == MFMediaType_Video && video_stream_index.is_none() {
                video_stream_index = Some(stream_idx);
            } else if major == MFMediaType_Audio && audio_stream_index.is_none() {
                audio_stream_index = Some(stream_idx);
            }
        }
    }
    let vstream = video_stream_index?;

    let _ = unsafe { reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false) };
    let _ = unsafe { reader.SetStreamSelection(vstream, true) };
    if let Some(astream) = audio_stream_index {
        let _ = unsafe { reader.SetStreamSelection(astream, true) };
    }

    let out_vmt = unsafe { MFCreateMediaType() }.ok()?;
    let _ = unsafe { out_vmt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video) };
    let _ = unsafe { out_vmt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32) };
    unsafe { reader.SetCurrentMediaType(vstream, None, &out_vmt) }.ok()?;

    let cur = unsafe { reader.GetCurrentMediaType(vstream) }.ok()?;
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
    let stride_i = unsafe { cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|v| (v as i32) as isize)
        .unwrap_or((width.saturating_mul(4)) as isize);
    let stride = if stride_i == 0 {
        (width.saturating_mul(4)) as isize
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
            video_stream_index: vstream,
            audio_stream_index: active_audio_stream,
            audio_rate,
            audio_channels,
        },
    ))
}

#[cfg(target_os = "windows")]
fn mf_sample_to_color_image(
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
    sw: usize,
    sh: usize,
    stride: isize,
    dw: usize,
    dh: usize,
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
        Some(bgra_stride_to_color_image(slice, sw, sh, stride, dw, dh))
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
    use eframe::egui::Color32;
    let out_w = if dw > 0 { dw } else { sw };
    let out_h = if dh > 0 { dh } else { sh };
    let abs_stride = stride.unsigned_abs();
    if sw == 0 || sh == 0 || out_w == 0 || out_h == 0 || abs_stride == 0 {
        return eframe::egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]);
    }
    let mut pixels = vec![Color32::BLACK; out_w.saturating_mul(out_h)];
    let bottom_up = stride < 0;
    if out_w == sw && out_h == sh {
        let row_bytes = sw.saturating_mul(4);
        for y in 0..sh {
            let src_row = if bottom_up { sh - 1 - y } else { y };
            let src_off = src_row.saturating_mul(abs_stride);
            let dst_row = &mut pixels[y * sw..(y + 1) * sw];
            if let Some(row_slice) = src.get(src_off..src_off.saturating_add(row_bytes)) {
                for (dst_px, bgra) in dst_row.iter_mut().zip(row_slice.chunks_exact(4)) {
                    *dst_px = Color32::from_rgb(bgra[2], bgra[1], bgra[0]);
                }
            }
        }
    } else {
        let sx_map: Vec<usize> = (0..out_w)
            .map(|x| ((x * sw) / out_w).min(sw - 1).saturating_mul(4))
            .collect();
        for y in 0..out_h {
            let sy = ((y * sh) / out_h).min(sh - 1);
            let src_row = if bottom_up { sh - 1 - sy } else { sy };
            let src_off = src_row.saturating_mul(abs_stride);
            let dst_row = &mut pixels[y * out_w..(y + 1) * out_w];
            if let Some(row_slice) = src.get(src_off..src_off.saturating_add(sw.saturating_mul(4)))
            {
                for (dst_px, &sx_byte) in dst_row.iter_mut().zip(sx_map.iter()) {
                    if let Some(bgra) = row_slice.get(sx_byte..sx_byte + 3) {
                        *dst_px = Color32::from_rgb(bgra[2], bgra[1], bgra[0]);
                    }
                }
            }
        }
    }
    eframe::egui::ColorImage::new([out_w, out_h], pixels)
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
fn mf_probe_open(path: &std::path::Path) -> Option<MfProbe> {
    use windows::Win32::Media::MediaFoundation::{
        MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    let path_buf = path.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_ok = hr.is_ok();
        let _ = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
        let result = open_mf_reader(&path_buf).map(|(_, p)| p);
        let _ = unsafe { MFShutdown() };
        if com_ok {
            unsafe { CoUninitialize() };
        }
        let _ = tx.send(result);
    });
    let _ = handle.join();
    rx.recv().ok()?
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
    frame_slot: Arc<Mutex<Option<eframe::egui::ColorImage>>>,
    state: Arc<Mutex<SharedState>>,
    audio_flags: Arc<AudioFlags>,
    playing_flag: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    decode_child: Arc<Mutex<Option<std::process::Child>>>,
    audio_child: Arc<Mutex<Option<std::process::Child>>>,
    decode_thread: Option<std::thread::JoinHandle<()>>,
    audio_thread: Option<std::thread::JoinHandle<()>>,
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
            backend: BackendKind::Ffmpeg,
            #[cfg(target_os = "windows")]
            mf_seek_req: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "windows")]
            mf_thread: None,
        };
        #[cfg(target_os = "windows")]
        {
            if let Some(probe) = mf_probe_open(&session.local_path) {
                session.duration_secs = probe.duration_secs;
                session.fps = probe.fps;
                let (dw, dh) =
                    target_decode_dimensions(probe.width, probe.height, max_edge);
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
                session.spawn_mf_thread(start);
                return session;
            }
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
    fn spawn_mf_thread(&mut self, start_secs: f64) {
        use windows::Win32::Media::MediaFoundation::{
            MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ANY_STREAM,
        };
        let path_buf = self.local_path.clone();
        let (dw, dh) = (self.decode_w, self.decode_h);
        let fps = self.fps;
        let slot = Arc::clone(&self.frame_slot);
        let state = Arc::clone(&self.state);
        let stop = Arc::clone(&self.stop);
        let playing_flag = Arc::clone(&self.playing_flag);
        let seek_slot = Arc::clone(&self.mf_seek_req);
        let audio_flags = Arc::clone(&self.audio_flags);
        let ctx = self.ctx.clone();
        self.stop.store(false, Ordering::SeqCst);
        *lock_recover(&seek_slot) = if start_secs > 0.0 {
            Some(start_secs)
        } else {
            None
        };
        self.mf_thread = Some(std::thread::spawn(move || {
            use windows::Win32::Media::MediaFoundation::{
                MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
            };
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_ok = hr.is_ok();
            let _ = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
            let opened = open_mf_reader(&path_buf);
            if let Some((reader_wrap, probe)) = opened {
                let reader = reader_wrap.0;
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
                let mut anchor_pos = start_secs;
                let mut last_frame_pos = start_secs;
                let mut was_playing = false;

                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let seek_req = lock_recover(&seek_slot).take();
                    if let Some(s) = seek_req {
                        mf_apply_seek(&reader, s);
                        lock_recover(&audio_buffer).clear();
                        anchor = Instant::now();
                        anchor_pos = s;
                        last_frame_pos = s;
                        {
                            let mut st = lock_recover(&state);
                            st.position_secs = s;
                            st.ended = false;
                        }
                    }
                    let is_playing = {
                        let st = lock_recover(&state);
                        st.playing && !st.ended
                    };
                    if !is_playing {
                        was_playing = false;
                        std::thread::sleep(Duration::from_millis(12));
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
                            let now = Instant::now();
                            let target = anchor + Duration::from_secs_f64(media_delta.min(5.0));
                            let late_by = now.saturating_duration_since(target);
                            let skip_upload =
                                media_delta > 0.0 && late_by > Duration::from_millis(65);
                            if !skip_upload {
                                let (out_w, out_h) = if dw > 0 && dh > 0 {
                                    (dw as usize, dh as usize)
                                } else {
                                    (probe.width as usize, probe.height as usize)
                                };
                                if let Some(img) = mf_sample_to_color_image(
                                    smp,
                                    probe.width as usize,
                                    probe.height as usize,
                                    probe.stride,
                                    out_w,
                                    out_h,
                                ) {
                                    *lock_recover(&slot) = Some(img);
                                    ctx.request_repaint();
                                }
                            }
                            if media_delta > 0.0 && media_delta < 5.0 {
                                let now_after = Instant::now();
                                if target > now_after {
                                    let wait = (target - now_after).min(Duration::from_millis(80));
                                    std::thread::sleep(wait);
                                } else if late_by > Duration::from_millis(250) {
                                    anchor = now_after;
                                    anchor_pos = frame_pos;
                                }
                            } else if media_delta >= 5.0 {
                                anchor = Instant::now();
                                anchor_pos = frame_pos;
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
        #[cfg(target_os = "windows")]
        if let Some(t) = self.mf_thread.take() {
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
        #[cfg(target_os = "windows")]
        let mf_active = self.backend == BackendKind::MediaFoundation;
        #[cfg(not(target_os = "windows"))]
        let mf_active = false;
        if mf_active {
            #[cfg(target_os = "windows")]
            if self.mf_thread.is_none() {
                let pos = lock_recover(&self.state).position_secs;
                self.spawn_mf_thread(pos);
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
            *lock_recover(&self.frame_slot) = None;
            return;
        }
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
