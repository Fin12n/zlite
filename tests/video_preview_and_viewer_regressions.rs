use eframe::egui::{Pos2, Rect, Vec2};
use serde_json::json;
use zalo_rust::chat::{
    apply_vanish_expiry, format_video_duration_ms, merge_thread_into,
    video_duration_ms_from_content, video_file_size_from_content, video_size_from_content,
    ChatMessage, Thread, VANISH_EXPIRED_TEXT,
};
use zalo_rust::gui::{
    classify_video_click, compute_video_thumb_size, layout_video_viewer_controls,
    media_source_size, VideoClickZone,
};
use zalo_rust::store::{MessageStore, StoredMessage, StoredThread};

fn video_msg(
    id: &str,
    media_size: Option<[u32; 2]>,
    video_duration_ms: Option<u64>,
    video_file_size: Option<u64>,
) -> ChatMessage {
    ChatMessage {
        id: id.into(),
        sender: "Bùi Thị Hà".into(),
        text: "[Video]".into(),
        ts: 1_798_400_000_000,
        link_url: Some("https://video-cdn.zdn.vn/clip_ori.mp4".into()),
        link_thumb: Some("https://photo-cdn.zdn.vn/thumb.jpg".into()),
        link_src: Some("Video Zalo".into()),
        media_size,
        video_duration_ms,
        video_file_size,
        ..Default::default()
    }
}

#[test]
fn phase1_video_duration_and_file_size_parse_variants() {
    // Nested params object with numeric values
    let c1 = json!({
        "params": {
            "duration": 15400,
            "fileSize": 4194304,
            "video_width": 1280,
            "video_height": 720
        }
    });
    assert_eq!(video_duration_ms_from_content(&c1), Some(15400));
    assert_eq!(video_file_size_from_content(&c1), Some(4_194_304));
    assert_eq!(video_size_from_content(&c1), Some([1280, 720]));

    // Stringified params JSON with string numbers & fSize alias
    let c2 = json!({
        "params": r#"{"duration":"95000","fSize":"2048576","video_width":"720","video_height":"1280"}"#
    });
    assert_eq!(video_duration_ms_from_content(&c2), Some(95000));
    assert_eq!(video_file_size_from_content(&c2), Some(2_048_576));
    assert_eq!(video_size_from_content(&c2), Some([720, 1280]));

    // Top-level fields on object or JSON string content
    let c3 = json!({ "duration": 62000.4, "fileSize": 1024 });
    assert_eq!(video_duration_ms_from_content(&c3), Some(62000));
    assert_eq!(video_file_size_from_content(&c3), Some(1024));

    let c4 = json!(r#"{"duration": 12000, "fileSize": 512000}"#);
    assert_eq!(video_duration_ms_from_content(&c4), Some(12000));
    assert_eq!(video_file_size_from_content(&c4), Some(512_000));

    // Zero, negative, or invalid values return None
    assert_eq!(video_duration_ms_from_content(&json!({ "duration": 0 })), None);
    assert_eq!(video_duration_ms_from_content(&json!({ "duration": -500 })), None);
    assert_eq!(video_duration_ms_from_content(&json!({ "duration": "abc" })), None);
    assert_eq!(video_file_size_from_content(&json!({ "fileSize": 0 })), None);
    assert_eq!(video_file_size_from_content(&json!({ "params": {} })), None);
}

#[test]
fn phase1_format_video_duration_matches_zalo_pc_rules() {
    assert_eq!(format_video_duration_ms(0), None);
    // Rounding like Math.round(ms / 1000.0)
    assert_eq!(format_video_duration_ms(400), Some("00:00".into()));
    assert_eq!(format_video_duration_ms(500), Some("00:01".into()));
    assert_eq!(format_video_duration_ms(5_400), Some("00:05".into()));
    assert_eq!(format_video_duration_ms(5_600), Some("00:06".into()));
    assert_eq!(format_video_duration_ms(65_000), Some("01:05".into()));
    assert_eq!(format_video_duration_ms(950_000), Some("15:50".into()));
    // >= 1 hour formats as H:MM:SS
    assert_eq!(format_video_duration_ms(3_600_000), Some("1:00:00".into()));
    assert_eq!(format_video_duration_ms(3_661_000), Some("1:01:01".into()));
}

#[test]
fn phase1_merge_and_vanish_preserve_and_clear_video_metadata() {
    let mut target = Thread {
        id: "t-merge-vid".into(),
        name: "Bùi Thị Hà".into(),
        messages: vec![video_msg("vid-1", None, None, None)],
        ..Default::default()
    };
    let incoming = Thread {
        id: "t-merge-vid".into(),
        name: "Bùi Thị Hà".into(),
        messages: vec![video_msg(
            "vid-1",
            Some([1920, 1080]),
            Some(42_000),
            Some(8_000_000),
        )],
        ..Default::default()
    };
    merge_thread_into(&mut target, incoming, false);
    assert_eq!(target.messages.len(), 1);
    assert_eq!(target.messages[0].media_size, Some([1920, 1080]));
    assert_eq!(target.messages[0].video_duration_ms, Some(42_000));
    assert_eq!(target.messages[0].video_file_size, Some(8_000_000));

    // Existing non-empty metadata is not overwritten by another merge
    let incoming2 = Thread {
        id: "t-merge-vid".into(),
        name: "Bùi Thị Hà".into(),
        messages: vec![video_msg(
            "vid-1",
            Some([640, 480]),
            Some(10_000),
            Some(1_000),
        )],
        ..Default::default()
    };
    merge_thread_into(&mut target, incoming2, false);
    assert_eq!(target.messages[0].video_duration_ms, Some(42_000));
    assert_eq!(target.messages[0].video_file_size, Some(8_000_000));

    // Vanish expiry clears video metadata too
    let base = &mut target.messages[0];
    assert!(apply_vanish_expiry(base));
    assert_eq!(base.text, VANISH_EXPIRED_TEXT);
    assert_eq!(base.media_size, None);
    assert_eq!(base.video_duration_ms, None);
    assert_eq!(base.video_file_size, None);
}

#[test]
fn phase1_sqlite_roundtrip_video_duration_and_file_size() {
    let mut store = MessageStore::open(":memory:").expect("open in-memory store");
    store
        .upsert_thread(&StoredThread {
            thread_id: "t-video".into(),
            name: "Video Thread".into(),
            is_group: false,
            last_ts: 1_798_400_000_000,
            ..Default::default()
        })
        .expect("upsert thread");

    let msg = video_msg("vid-persist", Some([1280, 720]), Some(18_500), Some(3_456_789));
    let mut stored = StoredMessage::from(&msg);
    stored.thread_id = "t-video".into();
    assert!(stored.raw_json.contains("\"video_duration_ms\":18500"));
    assert!(stored.raw_json.contains("\"video_file_size\":3456789"));
    store.upsert_message(&stored).expect("upsert video message");

    let rows = store.messages_for("t-video", 10).expect("load rows");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].raw_json.contains("\"video_duration_ms\":18500"));
    assert!(rows[0].raw_json.contains("\"video_file_size\":3456789"));

    // Updating with a row that lacks video metadata preserves existing meta keys
    let bare = video_msg("vid-persist", None, None, None);
    let mut bare_stored = StoredMessage::from(&bare);
    bare_stored.thread_id = "t-video".into();
    store
        .upsert_message(&bare_stored)
        .expect("upsert bare message");
    let rows_after = store.messages_for("t-video", 10).expect("reload rows");
    assert!(rows_after[0].raw_json.contains("\"video_duration_ms\":18500"));
    assert!(rows_after[0].raw_json.contains("\"video_file_size\":3456789"));
}

use zalo_rust::video_player::{
    bgra_stride_to_rgba, clamp_seek_secs, compute_download_percent, parse_ffmpeg_probe_output,
    target_decode_dimensions, PlayerBackendStatus, VideoPlaybackSession,
};

#[test]
fn phase2_3_compute_download_percent_handles_bounds_and_overflow() {
    assert_eq!(compute_download_percent(0, None), 0);
    assert_eq!(compute_download_percent(1024, None), 0);
    assert_eq!(compute_download_percent(1024, Some(0)), 0);
    assert_eq!(compute_download_percent(0, Some(1000)), 0);
    assert_eq!(compute_download_percent(500, Some(1000)), 50);
    assert_eq!(compute_download_percent(1000, Some(1000)), 100);
    assert_eq!(compute_download_percent(2500, Some(1000)), 100);
    assert_eq!(compute_download_percent(u64::MAX, Some(u64::MAX)), 100);
}

#[test]
fn phase2_3_clamp_seek_secs_handles_nan_negative_and_overflow() {
    assert_eq!(clamp_seek_secs(-5.0, 60.0), 0.0);
    assert_eq!(clamp_seek_secs(f64::NAN, 60.0), 0.0);
    assert_eq!(clamp_seek_secs(f64::INFINITY, 60.0), 0.0);
    assert_eq!(clamp_seek_secs(f64::NEG_INFINITY, 60.0), 0.0);
    assert_eq!(clamp_seek_secs(12.5, 60.0), 12.5);
    assert_eq!(clamp_seek_secs(90.0, 60.0), 60.0);
    assert_eq!(clamp_seek_secs(10.0, 0.0), 0.0);
    assert_eq!(clamp_seek_secs(10.0, f64::NAN), 0.0);
}

#[test]
fn phase2_3_target_decode_dimensions_preserves_aspect_and_even_numbers() {
    // 1920x1080 scaled to max_edge=640 -> 640x360
    assert_eq!(target_decode_dimensions(1920, 1080, 640), (640, 360));
    // Portrait 1080x1920 scaled to max_edge=640 -> 360x640
    assert_eq!(target_decode_dimensions(1080, 1920, 640), (360, 640));
    // Never upscales small videos, keeps even dimensions
    let (w, h) = target_decode_dimensions(321, 241, 1280);
    assert_eq!(w % 2, 0);
    assert_eq!(h % 2, 0);
    assert!(w >= 320 && h >= 240);
    // Zero inputs never panic and produce >= 2x2 even
    let (zw, zh) = target_decode_dimensions(0, 0, 640);
    assert!(zw >= 2 && zh >= 2 && zw % 2 == 0 && zh % 2 == 0);
}

#[test]
fn phase2_3_parse_ffmpeg_probe_output_handles_spaced_fps_and_tbr() {
    let sample_fps = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':
  Duration: 00:01:23.45, start: 0.000000, bitrate: 1500 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p, 1920x1080 [SAR 1:1 DAR 16:9], 29.97 fps, 29.97 tbr, 30k tbn
";
    let parsed = parse_ffmpeg_probe_output(sample_fps).expect("must parse spaced fps");
    assert!((parsed.0 - 83.45).abs() < 0.01);
    assert_eq!(parsed.1, 1920);
    assert_eq!(parsed.2, 1080);
    assert!((parsed.3 - 29.97).abs() < 0.01);

    let sample_tbr = "\
  Duration: 01:02:03.50, start: 0.000000
  Stream #0:0: Video: hevc, yuv420p, 720x1280, 24 tbr, 1200k tbn
";
    let parsed_tbr = parse_ffmpeg_probe_output(sample_tbr).expect("must parse tbr fallback");
    assert!((parsed_tbr.0 - 3723.5).abs() < 0.01);
    assert_eq!(parsed_tbr.1, 720);
    assert_eq!(parsed_tbr.2, 1280);
    assert!((parsed_tbr.3 - 24.0).abs() < 0.01);

    assert!(parse_ffmpeg_probe_output("no video stream here").is_none());
}

#[test]
fn phase2_3_video_session_missing_file_fails_gracefully_without_panic() {
    let ctx = eframe::egui::Context::default();
    let mut sess = VideoPlaybackSession::open(
        std::path::PathBuf::from("non_existent_video_file_for_test_12345.mp4"),
        0.0,
        640,
        true,
        0.8,
        ctx,
    );
    let snap = sess.snapshot();
    assert!(matches!(
        snap.backend,
        PlayerBackendStatus::MissingFfmpeg | PlayerBackendStatus::Error(_)
    ));
    assert!(!snap.playing);
    sess.play();
    sess.pause();
    sess.seek(5.0);
    sess.set_muted(false);
    sess.set_volume(0.5);
    assert!(sess.poll_frame().is_none());
    sess.stop();
}


#[test]
fn phase4_classify_video_click_separates_play_inline_viewer_and_save() {
    let media_rect = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(385.0, 217.0));
    let play_rect = Rect::from_center_size(media_rect.center(), Vec2::splat(46.0));
    let save_rect = Rect::from_min_size(
        Pos2::new(media_rect.right() - 36.0, media_rect.top() + 6.0),
        Vec2::splat(30.0),
    );

    // Case 1: Clicking center Play button -> PlayInline
    assert_eq!(
        classify_video_click(media_rect, play_rect, Some(save_rect), media_rect.center()),
        VideoClickZone::PlayInline
    );
    assert_eq!(
        classify_video_click(
            media_rect,
            play_rect,
            Some(save_rect),
            play_rect.min + Vec2::new(2.0, 2.0)
        ),
        VideoClickZone::PlayInline
    );

    // Case 2: Clicking video background outside Play & Save -> OpenViewer (Unified MediaViewer)
    assert_eq!(
        classify_video_click(
            media_rect,
            play_rect,
            Some(save_rect),
            Pos2::new(media_rect.left() + 20.0, media_rect.top() + 20.0)
        ),
        VideoClickZone::OpenViewer
    );
    assert_eq!(
        classify_video_click(
            media_rect,
            play_rect,
            None,
            Pos2::new(media_rect.right() - 10.0, media_rect.bottom() - 10.0)
        ),
        VideoClickZone::OpenViewer
    );

    // Case 3: Clicking top-right Save overlay -> Save (highest priority even on tiny video)
    assert_eq!(
        classify_video_click(media_rect, play_rect, Some(save_rect), save_rect.center()),
        VideoClickZone::Save
    );
    assert_eq!(
        classify_video_click(media_rect, save_rect, Some(save_rect), save_rect.center()),
        VideoClickZone::Save
    );

    // Case 4: Clicking outside media rect -> None
    assert_eq!(
        classify_video_click(
            media_rect,
            play_rect,
            Some(save_rect),
            Pos2::new(10.0, 10.0)
        ),
        VideoClickZone::None
    );
}

#[test]
fn phase4_video_thumb_sizing_and_source_size_prevent_layout_jump() {
    let landscape = video_msg("v-land", Some([1920, 1080]), Some(15_000), Some(1_000_000));
    assert_eq!(
        media_source_size(&landscape, None),
        Some(Vec2::new(1920.0, 1080.0))
    );
    let (lw, lh) = compute_video_thumb_size(1920, 1080, 420.0);
    assert!(lw <= 385.0 && lh <= 289.0 && lw > lh);

    let portrait = video_msg("v-port", Some([720, 1280]), Some(30_000), Some(2_000_000));
    assert_eq!(
        media_source_size(&portrait, None),
        Some(Vec2::new(720.0, 1280.0))
    );
    let (pw, ph) = compute_video_thumb_size(720, 1280, 420.0);
    assert!(pw <= 260.0 && ph <= 340.0 && ph > pw);
}


#[test]
fn phase5_bgra_stride_to_rgba_handles_positive_negative_stride_and_short_buffer() {
    // 2x2 image with positive stride = 12 (4 padding bytes per row)
    // Row 0: pixel(0,0) BGRA=(10,20,30,0), pixel(1,0) BGRA=(40,50,60,128), pad(99,99,99,99)
    // Row 1: pixel(0,1) BGRA=(70,80,90,0), pixel(1,1) BGRA=(100,110,120,255), pad(88,88,88,88)
    let src_padded: Vec<u8> = vec![
        10, 20, 30, 0, 40, 50, 60, 128, 99, 99, 99, 99,
        70, 80, 90, 0, 100, 110, 120, 255, 88, 88, 88, 88,
    ];
    let rgba_pos = bgra_stride_to_rgba(&src_padded, 2, 2, 12);
    assert_eq!(
        rgba_pos,
        vec![
            30, 20, 10, 255, 60, 50, 40, 255,
            90, 80, 70, 255, 120, 110, 100, 255,
        ]
    );

    // 2x2 image with negative stride = -8 (bottom-up rows)
    let src_bottom_up: Vec<u8> = vec![
        70, 80, 90, 0, 100, 110, 120, 0,
        10, 20, 30, 0, 40, 50, 60, 0,
    ];
    let rgba_neg = bgra_stride_to_rgba(&src_bottom_up, 2, 2, -8);
    assert_eq!(
        rgba_neg,
        vec![
            30, 20, 10, 255, 60, 50, 40, 255,
            90, 80, 70, 255, 120, 110, 100, 255,
        ]
    );

    // Short/empty buffers must never panic
    let short = bgra_stride_to_rgba(&[1, 2, 3], 4, 4, 16);
    assert_eq!(short.len(), 4 * 4 * 4);
    assert!(bgra_stride_to_rgba(&[], 0, 2, 8).is_empty());
    assert!(bgra_stride_to_rgba(&[], 2, 0, 8).is_empty());

    // Direct 1-pass BGRA -> ColorImage (same-size, negative stride, and downscale)
    let img_neg = zalo_rust::video_player::bgra_stride_to_color_image(&src_bottom_up, 2, 2, -8, 2, 2);
    assert_eq!(img_neg.resolution(), [2, 2]);
    assert_eq!(img_neg.pixels()[0], eframe::egui::Color32::from_rgb(30, 20, 10));
    assert_eq!(img_neg.pixels()[3], eframe::egui::Color32::from_rgb(120, 110, 100));
    let img_scaled = zalo_rust::video_player::bgra_stride_to_color_image(&src_padded, 2, 2, 12, 1, 1);
    assert_eq!(img_scaled.resolution(), [1, 1]);
    assert_eq!(img_scaled.pixels()[0], eframe::egui::Color32::from_rgb(30, 20, 10));
}

#[test]
fn phase5_video_viewer_control_bar_never_overlaps_across_widths() {
    for width in [360.0_f32, 420.0, 480.0, 560.0, 720.0, 1280.0] {
        let bar_r = Rect::from_min_size(Pos2::new(100.0, 600.0), Vec2::new(width, 44.0));
        let rects = layout_video_viewer_controls(bar_r);

        assert!(
            rects.play_r.left() >= bar_r.left() && rects.ext_r.right() <= bar_r.right(),
            "controls must stay inside bar_r at width={width}"
        );
        assert!(
            rects.play_r.right() <= rects.seek_r.left(),
            "play_r overlaps seek_r at width={width}"
        );
        assert!(
            rects.seek_r.right() <= rects.time_r.left(),
            "seek_r overlaps time_r at width={width}"
        );
        assert!(
            rects.time_r.right() <= rects.mute_r.left(),
            "time_r overlaps mute_r at width={width}"
        );
        assert!(
            rects.mute_r.right() <= rects.vol_r.left(),
            "mute_r overlaps vol_r at width={width}"
        );
        assert!(
            rects.vol_r.right() <= rects.ext_r.left(),
            "vol_r must NEVER overlap ext_r ('Phát trên máy') at width={width}: vol_r={:?}, ext_r={:?}",
            rects.vol_r,
            rects.ext_r
        );
        assert!(
            rects.seek_r.width() >= 20.0 && rects.vol_r.width() >= 40.0,
            "seek_r and vol_r must remain usable at width={width}"
        );
        if width >= 720.0 {
            assert!(
                rects.seek_r.width() >= 200.0,
                "seek_r must expand across available middle width at width={width}, got {}",
                rects.seek_r.width()
            );
        }
    }
}

#[test]
fn phase5_normalize_pcm_to_stereo_handles_mono_stereo_and_multichannel() {
    use zalo_rust::video_player::normalize_pcm_to_stereo;

    // Mono duplicates each sample into L/R
    assert_eq!(
        normalize_pcm_to_stereo(&[0.25, -0.5, 1.0], 1),
        vec![0.25, 0.25, -0.5, -0.5, 1.0, 1.0]
    );
    // Stereo passes through unchanged
    assert_eq!(
        normalize_pcm_to_stereo(&[0.1, 0.2, 0.3, 0.4], 2),
        vec![0.1, 0.2, 0.3, 0.4]
    );
    // 5.1 (6 channels) takes front L/R channels
    assert_eq!(
        normalize_pcm_to_stereo(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2], 6),
        vec![0.1, 0.2, 0.7, 0.8]
    );
    // Zero channels or empty slice never panic
    assert!(normalize_pcm_to_stereo(&[0.1, 0.2], 0).is_empty());
    assert!(normalize_pcm_to_stereo(&[], 2).is_empty());
}

#[test]
fn phase5_media_foundation_guards_prevent_null_guid_crash_and_stride_bug() {
    let src = std::fs::read_to_string("src/video_player.rs")
        .expect("must read src/video_player.rs");
    // Passing std::ptr::null() to IMFSourceReader::SetCurrentPosition causes
    // immediate 0xc0000005 STATUS_ACCESS_VIOLATION in mfreadwrite.dll.
    assert!(
        !src.contains("SetCurrentPosition(std::ptr::null()"),
        "SetCurrentPosition must pass &GUID::zeroed(), never std::ptr::null()"
    );
    assert!(
        src.contains("SetCurrentPosition(&guid_null, &pv)"),
        "SetCurrentPosition must pass non-null GUID_NULL pointer"
    );
    // MF_MT_DEFAULT_STRIDE is UINT32 (signed i32), never UINT64.
    assert!(
        !src.contains("GetUINT64(&windows::Win32::Media::MediaFoundation::MF_MT_DEFAULT_STRIDE)")
            && !src.contains("GetUINT64(&MF_MT_DEFAULT_STRIDE)"),
        "MF_MT_DEFAULT_STRIDE must be read with GetUINT32"
    );
    // ReadSample returns 0-based stream index, never MF_SOURCE_READER_FIRST_VIDEO_STREAM.
    assert!(
        src.contains("actual == probe.video_stream_index"),
        "ReadSample actual stream index must compare against discovered 0-based video_stream_index"
    );
}

#[cfg(target_os = "windows")]
#[test]
fn phase5_windows_mf_real_playback_and_seek_never_crash() {
    // Build a minimal valid uncompressed RGB24 AVI (2 frames, 16x16 @ 10fps)
    // so Windows Media Foundation actually opens, decodes, seeks, and replays it.
    let mut avi = Vec::<u8>::new();
    let w: u32 = 16;
    let h: u32 = 16;
    let frame_size: u32 = w * h * 3; // 768 bytes (row = 48 bytes, already 4-byte aligned)
    let num_frames: u32 = 4;

    // Helper to build RIFF/LIST chunks
    let make_chunk = |tag: &[u8; 4], payload: &[u8]| -> Vec<u8> {
        let mut c = Vec::with_capacity(8 + payload.len() + 1);
        c.extend_from_slice(tag);
        c.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        c.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            c.push(0);
        }
        c
    };
    let make_list = |kind: &[u8; 4], body: &[u8]| -> Vec<u8> {
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend_from_slice(kind);
        payload.extend_from_slice(body);
        make_chunk(b"LIST", &payload)
    };

    // avih (56 bytes)
    let mut avih = Vec::with_capacity(56);
    avih.extend_from_slice(&100_000u32.to_le_bytes()); // dwMicroSecPerFrame (10 fps)
    avih.extend_from_slice(&(frame_size * 10).to_le_bytes()); // dwMaxBytesPerSec
    avih.extend_from_slice(&0u32.to_le_bytes()); // dwPaddingGranularity
    avih.extend_from_slice(&0x10u32.to_le_bytes()); // dwFlags (AVIF_HASINDEX)
    avih.extend_from_slice(&num_frames.to_le_bytes()); // dwTotalFrames
    avih.extend_from_slice(&0u32.to_le_bytes()); // dwInitialFrames
    avih.extend_from_slice(&1u32.to_le_bytes()); // dwStreams
    avih.extend_from_slice(&frame_size.to_le_bytes()); // dwSuggestedBufferSize
    avih.extend_from_slice(&w.to_le_bytes());
    avih.extend_from_slice(&h.to_le_bytes());
    avih.extend_from_slice(&[0u8; 16]); // dwReserved[4]

    // strh (56 bytes)
    let mut strh = Vec::with_capacity(56);
    strh.extend_from_slice(b"vids");
    strh.extend_from_slice(b"DIB ");
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwFlags
    strh.extend_from_slice(&0u16.to_le_bytes()); // wPriority
    strh.extend_from_slice(&0u16.to_le_bytes()); // wLanguage
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwInitialFrames
    strh.extend_from_slice(&1u32.to_le_bytes()); // dwScale
    strh.extend_from_slice(&10u32.to_le_bytes()); // dwRate (10 fps)
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwStart
    strh.extend_from_slice(&num_frames.to_le_bytes()); // dwLength
    strh.extend_from_slice(&frame_size.to_le_bytes()); // dwSuggestedBufferSize
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwQuality
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwSampleSize
    strh.extend_from_slice(&[0u8; 8]); // rcFrame

    // strf: BITMAPINFOHEADER (40 bytes)
    let mut strf = Vec::with_capacity(40);
    strf.extend_from_slice(&40u32.to_le_bytes()); // biSize
    strf.extend_from_slice(&(w as i32).to_le_bytes());
    strf.extend_from_slice(&(h as i32).to_le_bytes());
    strf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    strf.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    strf.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    strf.extend_from_slice(&frame_size.to_le_bytes());
    strf.extend_from_slice(&[0u8; 16]);

    let mut strl_body = Vec::new();
    strl_body.extend_from_slice(&make_chunk(b"strh", &strh));
    strl_body.extend_from_slice(&make_chunk(b"strf", &strf));

    let mut hdrl_body = Vec::new();
    hdrl_body.extend_from_slice(&make_chunk(b"avih", &avih));
    hdrl_body.extend_from_slice(&make_list(b"strl", &strl_body));

    let mut movi_body = Vec::new();
    let mut idx1 = Vec::new();
    let mut offset: u32 = 4;
    for i in 0..num_frames {
        let mut frame = vec![0u8; frame_size as usize];
        for px in frame.chunks_exact_mut(3) {
            px[0] = (i * 50) as u8;
            px[1] = 120;
            px[2] = 220;
        }
        let chunk = make_chunk(b"00db", &frame);
        idx1.extend_from_slice(b"00db");
        idx1.extend_from_slice(&0x10u32.to_le_bytes()); // AVIIF_KEYFRAME
        idx1.extend_from_slice(&offset.to_le_bytes());
        idx1.extend_from_slice(&frame_size.to_le_bytes());
        offset += chunk.len() as u32;
        movi_body.extend_from_slice(&chunk);
    }

    let mut riff_body = Vec::new();
    riff_body.extend_from_slice(b"AVI ");
    riff_body.extend_from_slice(&make_list(b"hdrl", &hdrl_body));
    riff_body.extend_from_slice(&make_list(b"movi", &movi_body));
    riff_body.extend_from_slice(&make_chunk(b"idx1", &idx1));

    avi.extend_from_slice(b"RIFF");
    avi.extend_from_slice(&(riff_body.len() as u32).to_le_bytes());
    avi.extend_from_slice(&riff_body);

    let tmp_path = std::env::temp_dir().join(format!(
        "ctdozlite_mf_seek_test_{}.avi",
        std::process::id()
    ));
    std::fs::write(&tmp_path, &avi).expect("must write temp AVI");

    let ctx = eframe::egui::Context::default();
    let mut sess = VideoPlaybackSession::open(tmp_path.clone(), 0.0, 320, true, 0.5, ctx);
    assert_eq!(sess.snapshot().backend, PlayerBackendStatus::Ready);

    // Wait briefly for at least 1 decoded frame from Media Foundation
    let mut got_frame = false;
    for _ in 0..40 {
        if let Some(img) = sess.poll_frame() {
            assert_eq!(img.resolution(), [16, 16]);
            got_frame = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(got_frame, "Windows Media Foundation must decode at least one RGBA frame");

    // Seek MUST NOT crash (regression for 0xc0000005 STATUS_ACCESS_VIOLATION)
    sess.seek(0.1);
    std::thread::sleep(std::time::Duration::from_millis(80));
    sess.set_playback_rate(1.5);
    assert!((sess.snapshot().playback_rate - 1.5).abs() < 0.01);
    sess.set_playback_rate(10.0);
    assert!((sess.snapshot().playback_rate - 2.0).abs() < 0.01);
    sess.set_playback_rate(0.1);
    assert!((sess.snapshot().playback_rate - 0.5).abs() < 0.01);
    assert!(sess.snapshot().rendered_fps >= 0.0);
    sess.pause();
    sess.play();
    sess.seek(0.0);
    std::thread::sleep(std::time::Duration::from_millis(80));
    sess.stop();

    let _ = std::fs::remove_file(&tmp_path);
}

#[test]
fn phase6_inline_expand_vertical_volume_and_two_tier_viewer_guards() {
    let msg_src = std::fs::read_to_string("src/gui/messages.rs")
        .expect("must read src/gui/messages.rs");
    // Must not place a full-bar interact layer AFTER child buttons (steals Expand/Mute clicks).
    assert!(
        !msg_src.contains("video_inline_bar_bg"),
        "inline video control bar must not draw a trailing interact layer over child buttons"
    );
    assert!(
        msg_src.contains("SetInlineVolume"),
        "inline video must emit BubbleAction::SetInlineVolume from vertical volume slider"
    );
    assert!(
        msg_src.contains("video_inline_vol_v"),
        "inline video must render a vertical volume slider popup"
    );

    let modal_src = std::fs::read_to_string("src/gui/modals.rs")
        .expect("must read src/gui/modals.rs");
    assert!(
        !modal_src.contains("viewer_video_bar_bg"),
        "MediaViewer control bar must not draw a trailing interact layer over child buttons"
    );
    assert!(
        modal_src.contains("set_playback_rate"),
        "MediaViewer must wire playback speed control to VideoPlaybackSession::set_playback_rate"
    );
    assert!(
        modal_src.contains("-5s") && modal_src.contains("+5s"),
        "MediaViewer must expose -5s / +5s quick seek controls"
    );
}

#[test]
fn phase7_bgra_stride_to_color_image_rotated_handles_0_90_180_270_and_bottom_up() {
    use eframe::egui::Color32;
    use zalo_rust::video_player::bgra_stride_to_color_image_rotated;

    // 3x2 image (top-down, stride = 12):
    // Row 0: (0,0)=R(10)  (1,0)=R(20)  (2,0)=R(30)
    // Row 1: (0,1)=R(40)  (1,1)=R(50)  (2,1)=R(60)
    // BGRA bytes: [B=0, G=0, R=val, A=255]
    let src: Vec<u8> = vec![
        0, 0, 10, 255, 0, 0, 20, 255, 0, 0, 30, 255,
        0, 0, 40, 255, 0, 0, 50, 255, 0, 0, 60, 255,
    ];

    // 0 deg -> 3x2 unchanged
    let img0 = bgra_stride_to_color_image_rotated(&src, 3, 2, 12, 3, 2, 0);
    assert_eq!(img0.resolution(), [3, 2]);
    assert_eq!(img0.pixels()[0], Color32::from_rgb(10, 0, 0));
    assert_eq!(img0.pixels()[2], Color32::from_rgb(30, 0, 0));
    assert_eq!(img0.pixels()[5], Color32::from_rgb(60, 0, 0));

    // 90 deg CW -> 2x3:
    // Row 0: (0,1)=40, (0,0)=10
    // Row 1: (1,1)=50, (1,0)=20
    // Row 2: (2,1)=60, (2,0)=30
    let img90 = bgra_stride_to_color_image_rotated(&src, 3, 2, 12, 2, 3, 90);
    assert_eq!(img90.resolution(), [2, 3]);
    assert_eq!(img90.pixels()[0], Color32::from_rgb(40, 0, 0));
    assert_eq!(img90.pixels()[1], Color32::from_rgb(10, 0, 0));
    assert_eq!(img90.pixels()[4], Color32::from_rgb(60, 0, 0));
    assert_eq!(img90.pixels()[5], Color32::from_rgb(30, 0, 0));

    // 180 deg -> 3x2 flipped both axes:
    // Row 0: 60, 50, 40
    // Row 1: 30, 20, 10
    let img180 = bgra_stride_to_color_image_rotated(&src, 3, 2, 12, 3, 2, 180);
    assert_eq!(img180.resolution(), [3, 2]);
    assert_eq!(img180.pixels()[0], Color32::from_rgb(60, 0, 0));
    assert_eq!(img180.pixels()[5], Color32::from_rgb(10, 0, 0));

    // 270 deg CW (90 CCW) -> 2x3:
    // Row 0: (2,0)=30, (2,1)=60
    // Row 1: (1,0)=20, (1,1)=50
    // Row 2: (0,0)=10, (0,1)=40
    let img270 = bgra_stride_to_color_image_rotated(&src, 3, 2, 12, 2, 3, 270);
    assert_eq!(img270.resolution(), [2, 3]);
    assert_eq!(img270.pixels()[0], Color32::from_rgb(30, 0, 0));
    assert_eq!(img270.pixels()[1], Color32::from_rgb(60, 0, 0));
    assert_eq!(img270.pixels()[4], Color32::from_rgb(10, 0, 0));
    assert_eq!(img270.pixels()[5], Color32::from_rgb(40, 0, 0));

    // Negative stride (bottom-up) with 90 deg CW produces identical pixels when rows are reversed in buffer
    let src_bu: Vec<u8> = vec![
        0, 0, 40, 255, 0, 0, 50, 255, 0, 0, 60, 255,
        0, 0, 10, 255, 0, 0, 20, 255, 0, 0, 30, 255,
    ];
    let img90_bu = bgra_stride_to_color_image_rotated(&src_bu, 3, 2, -12, 2, 3, 90);
    assert_eq!(img90_bu.pixels(), img90.pixels());
}

#[test]
fn phase8_adaptive_video_quality_and_bandwidth_ema_match_youtube_tiers() {
    use zalo_rust::video_player::{
        estimated_network_bandwidth_kbps, recommended_max_edge_for_kbps,
        recommended_quality_for_kbps, record_network_bandwidth_kbps, VideoQualityPreset,
    };

    assert_eq!(recommended_quality_for_kbps(0.0), VideoQualityPreset::P720);
    assert_eq!(recommended_quality_for_kbps(800.0), VideoQualityPreset::P360);
    assert_eq!(recommended_quality_for_kbps(2_000.0), VideoQualityPreset::P480);
    assert_eq!(recommended_quality_for_kbps(5_000.0), VideoQualityPreset::P720);
    assert_eq!(recommended_quality_for_kbps(12_000.0), VideoQualityPreset::P1080);
    assert_eq!(recommended_max_edge_for_kbps(800.0), 640);
    assert_eq!(recommended_max_edge_for_kbps(12_000.0), 1920);

    // Preset cycling covers Auto -> 1080p -> 720p -> 480p -> 360p -> Auto
    assert_eq!(VideoQualityPreset::Auto.next(), VideoQualityPreset::P1080);
    assert_eq!(VideoQualityPreset::P1080.next(), VideoQualityPreset::P720);
    assert_eq!(VideoQualityPreset::P720.next(), VideoQualityPreset::P480);
    assert_eq!(VideoQualityPreset::P480.next(), VideoQualityPreset::P360);
    assert_eq!(VideoQualityPreset::P360.next(), VideoQualityPreset::Auto);

    // Invalid bandwidth samples are ignored; valid samples update EMA
    record_network_bandwidth_kbps(f64::NAN);
    record_network_bandwidth_kbps(-100.0);
    record_network_bandwidth_kbps(8_000.0);
    assert!(estimated_network_bandwidth_kbps() > 0.0);
}

#[test]
fn phase8_link_preview_youtube_shorts_and_relative_og_image_parsing() {
    use zalo_rust::chat::{extract_youtube_video_id, parse_html_link_metadata};

    assert_eq!(
        extract_youtube_video_id("https://www.youtube.com/shorts/AVrIIzrfVzc").as_deref(),
        Some("AVrIIzrfVzc")
    );
    assert_eq!(
        extract_youtube_video_id("https://m.youtube.com/shorts/A-5PN1wKXWo?feature=share")
            .as_deref(),
        Some("A-5PN1wKXWo")
    );
    assert_eq!(
        extract_youtube_video_id("https://youtu.be/dQw4w9WgXcQ?t=42").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=abc").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        extract_youtube_video_id("https://www.youtube.com/embed/dQw4w9WgXcQ").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(extract_youtube_video_id("https://example.com/shorts/12345678901"), None);

    let html = r#"
    <!doctype html>
    <html>
      <head>
        <title>
          Fallback   Title &amp; Demo
        </title>
        <meta property="og:title" content="Zalo Lite &amp; Link Preview &#39;Test&#39;">
        <meta name="description" content="Rich   preview   card">
        <meta property="og:image:secure_url" content="/assets/og-cover.png">
        <meta property="og:site_name" content="Zalo Lite Docs">
      </head>
      <body></body>
    </html>
    "#;
    let meta = parse_html_link_metadata("https://www.example.com/blog/post-1", html);
    assert_eq!(meta.title, "Zalo Lite & Link Preview 'Test'");
    assert_eq!(meta.desc, "Rich preview card");
    assert_eq!(meta.thumb, "https://www.example.com/assets/og-cover.png");
    assert_eq!(meta.src, "Zalo Lite Docs");
}

#[test]
fn phase9_native_codec_opt3_bgra_stride_to_rgba_rotated_all_angles_and_negative_stride() {
    use ctdozlite_native_video_codec::bgra_stride_to_rgba_rotated;

    // 2x2 BGRA image:
    // (0,0)=Red   (B=0, G=0, R=255)
    // (1,0)=Green (B=0, G=255, R=0)
    // (0,1)=Blue  (B=255, G=0, R=0)
    // (1,1)=White (B=255, G=255, R=255)
    let src: [u8; 16] = [
        0, 0, 255, 0, // (0,0) Red
        0, 255, 0, 0, // (1,0) Green
        255, 0, 0, 0, // (0,1) Blue
        255, 255, 255, 0, // (1,1) White
    ];

    let (w0, h0, rgba0) = bgra_stride_to_rgba_rotated(&src, 2, 2, 8, 2, 2, 0);
    assert_eq!((w0, h0), (2, 2));
    assert_eq!(&rgba0[0..4], &[255, 0, 0, 255]);
    assert_eq!(&rgba0[4..8], &[0, 255, 0, 255]);
    assert_eq!(&rgba0[8..12], &[0, 0, 255, 255]);
    assert_eq!(&rgba0[12..16], &[255, 255, 255, 255]);

    // 90 deg CW: (0,0) <- old (0,1)=Blue, (1,0) <- old (0,0)=Red
    let (w90, h90, rgba90) = bgra_stride_to_rgba_rotated(&src, 2, 2, 8, 2, 2, 90);
    assert_eq!((w90, h90), (2, 2));
    assert_eq!(&rgba90[0..4], &[0, 0, 255, 255]);
    assert_eq!(&rgba90[4..8], &[255, 0, 0, 255]);

    // 180 deg: (0,0) <- old (1,1)=White
    let (_, _, rgba180) = bgra_stride_to_rgba_rotated(&src, 2, 2, 8, 2, 2, 180);
    assert_eq!(&rgba180[0..4], &[255, 255, 255, 255]);
    assert_eq!(&rgba180[12..16], &[255, 0, 0, 255]);

    // 270 deg CW: (0,0) <- old (1,0)=Green
    let (_, _, rgba270) = bgra_stride_to_rgba_rotated(&src, 2, 2, 8, 2, 2, 270);
    assert_eq!(&rgba270[0..4], &[0, 255, 0, 255]);

    // Negative stride (bottom-up): row 0 in output comes from row 1 in src (Blue, White)
    let (_, _, rgba_neg) = bgra_stride_to_rgba_rotated(&src, 2, 2, -8, 2, 2, 0);
    assert_eq!(&rgba_neg[0..4], &[0, 0, 255, 255]);
    assert_eq!(&rgba_neg[4..8], &[255, 255, 255, 255]);

    // Ensure Cargo.toml compiles native-video-codec at opt-level = 3 in dev builds
    let cargo_toml = std::fs::read_to_string("Cargo.toml").expect("must read Cargo.toml");
    assert!(
        cargo_toml.contains("[profile.dev.package.ctdozlite-native-video-codec]")
            && cargo_toml.contains("opt-level = 3"),
        "Cargo.toml must compile ctdozlite-native-video-codec at opt-level = 3 in dev builds"
    );
}

#[test]
fn phase9_dev_debug_fps_shortcut_f12_and_ctrl_shift_i() {
    use zalo_rust::gui::is_dev_debug_shortcut;

    assert!(is_dev_debug_shortcut(true, false, false, false));
    assert!(is_dev_debug_shortcut(false, true, true, true));
    assert!(is_dev_debug_shortcut(true, true, true, true));
    assert!(!is_dev_debug_shortcut(false, true, false, true));
    assert!(!is_dev_debug_shortcut(false, false, true, true));
    assert!(!is_dev_debug_shortcut(false, true, true, false));
    assert!(!is_dev_debug_shortcut(false, false, false, false));
}

#[test]
fn phase9_short_text_bubble_width_is_compact_and_footer_preserves_right_aligned_space() {
    let src = std::fs::read_to_string("src/gui/messages.rs").expect("must read src/gui/messages.rs");
    assert!(
        src.contains("raw_total_bubble_w.max(44.0)"),
        "Plain short text/emoji bubbles must use compact 44px min width instead of 140px"
    );
    assert!(
        src.contains("let footer_w = total_bubble_w.max(150.0).min(avail_w);"),
        "Outgoing footer must keep at least 150px width so timestamp + receipt label never clips"
    );
}

#[test]
fn phase10_nv12_stride_to_rgba_rotated_converts_colors_angles_and_bad_bounds() {
    use ctdozlite_native_video_codec::nv12_stride_to_rgba_rotated;

    // 4x4 NV12 with stride=8 (padded), uv_offset=32 (4 rows * 8 bytes):
    // Top-left 2x2: bright white (Y=235, U=128, V=128)
    // Top-right 2x2: black (Y=16, U=128, V=128)
    // Bottom-left 2x2: blue-ish (Y=41, U=240, V=110)
    // Bottom-right 2x2: red-ish (Y=81, U=90, V=240)
    let stride = 8usize;
    let uv_offset = 4 * stride;
    let mut buf = vec![0u8; uv_offset + 2 * stride];
    for y in 0..4 {
        for x in 0..4 {
            buf[y * stride + x] = match (y < 2, x < 2) {
                (true, true) => 235,
                (true, false) => 16,
                (false, true) => 41,
                (false, false) => 81,
            };
        }
    }
    // UV plane: 2 chroma rows (cy=0 for y=0..2, cy=1 for y=2..4), 2 chroma pairs per row
    let set_uv = |b: &mut [u8], cy: usize, cx: usize, u: u8, v: u8| {
        let i = uv_offset + cy * stride + cx * 2;
        b[i] = u;
        b[i + 1] = v;
    };
    set_uv(&mut buf, 0, 0, 128, 128);
    set_uv(&mut buf, 0, 1, 128, 128);
    set_uv(&mut buf, 1, 0, 240, 110);
    set_uv(&mut buf, 1, 1, 90, 240);

    let (w0, h0, rgba0) = nv12_stride_to_rgba_rotated(&buf, 4, 4, stride, uv_offset, 4, 4, 0);
    assert_eq!((w0, h0), (4, 4));
    // (0,0) white
    assert!(rgba0[0] >= 250 && rgba0[1] >= 250 && rgba0[2] >= 250 && rgba0[3] == 255);
    // (2,0) black
    let blk = (0 * 4 + 2) * 4;
    assert!(rgba0[blk] <= 5 && rgba0[blk + 1] <= 5 && rgba0[blk + 2] <= 5);
    // (0,2) blue-dominant
    let blu = (2 * 4 + 0) * 4;
    assert!(rgba0[blu + 2] > 200 && rgba0[blu] < 40);
    // (2,2) red-dominant
    let red = (2 * 4 + 2) * 4;
    assert!(rgba0[red] > 200 && rgba0[red + 2] < 40);

    // 90 deg CW: (0,0) comes from old bottom-left (0,3) -> blue-dominant
    let (w90, h90, rgba90) = nv12_stride_to_rgba_rotated(&buf, 4, 4, stride, uv_offset, 4, 4, 90);
    assert_eq!((w90, h90), (4, 4));
    assert!(rgba90[2] > 200 && rgba90[0] < 40);

    // 180 deg: (0,0) comes from old bottom-right (3,3) -> red-dominant
    let (_, _, rgba180) = nv12_stride_to_rgba_rotated(&buf, 4, 4, stride, uv_offset, 4, 4, 180);
    assert!(rgba180[0] > 200 && rgba180[2] < 40);

    // 270 deg CW: (0,0) comes from old top-right (3,0) -> black
    let (_, _, rgba270) = nv12_stride_to_rgba_rotated(&buf, 4, 4, stride, uv_offset, 4, 4, 270);
    assert!(rgba270[0] <= 5 && rgba270[1] <= 5 && rgba270[2] <= 5);

    // Bad/short bounds never panic
    let (ew, eh, _) = nv12_stride_to_rgba_rotated(&[], 0, 0, 0, 0, 0, 0, 0);
    assert_eq!((ew, eh), (1, 1));
    let (sw, sh, _) = nv12_stride_to_rgba_rotated(&[128u8; 4], 4, 4, 8, 999, 2, 2, 90);
    assert_eq!((sw, sh), (2, 2));
}

#[test]
fn phase10_auto_abr_hysteresis_prevents_ping_pong_oscillation() {
    use zalo_rust::video_player::update_auto_abr_hysteresis;

    // Not downgraded yet: brief dip (< 2s) must NOT downgrade
    assert!(!update_auto_abr_hysteresis(false, 12.0, 1.5, 0.0));
    // Sustained low FPS (>= 2s at < 14 FPS) downgrades
    assert!(update_auto_abr_hysteresis(false, 12.5, 2.0, 0.0));
    // Zero FPS (startup/paused) never downgrades
    assert!(!update_auto_abr_hysteresis(false, 0.0, 5.0, 0.0));

    // Already downgraded: brief recovery (< 5s) must stay downgraded (no ping-pong!)
    assert!(update_auto_abr_hysteresis(true, 26.0, 0.0, 3.0));
    // Mediocre FPS (20 FPS) even for 10s stays downgraded
    assert!(update_auto_abr_hysteresis(true, 20.0, 0.0, 10.0));
    // Sustained smooth FPS (>= 24 FPS for >= 5s) upgrades back
    assert!(!update_auto_abr_hysteresis(true, 25.0, 0.0, 5.0));
}

#[test]
fn phase10_mf_hardware_nv12_and_nonblocking_stop_guards() {
    let src = std::fs::read_to_string("src/video_player.rs").expect("must read src/video_player.rs");
    assert!(
        src.contains("MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS")
            && src.contains("MF_LOW_LATENCY")
            && src.contains("MFVideoFormat_NV12"),
        "open_mf_reader must enable hardware transforms, low latency, and prefer NV12"
    );
    assert!(
        src.contains("nv12_stride_to_rgba_rotated"),
        "src/video_player.rs must convert NV12 samples via opt-level=3 native codec helper"
    );
    // stop_threads must NOT block UI thread with synchronous mf_thread.join()
    let stop_fn = src
        .split("fn stop_threads(&mut self)")
        .nth(1)
        .and_then(|s| s.split("pub fn poll_frame").next())
        .expect("must locate stop_threads");
    let mf_part = stop_fn.split("mf_thread").nth(1).unwrap_or("");
    assert!(
        !mf_part.contains(".join()"),
        "stop_threads must not synchronously join mf_thread on UI thread"
    );
}

#[test]
fn phase11_short_emoji_bubble_is_44px_without_legacy_ts_min_w_bloat() {
    use zalo_rust::gui::compute_compact_text_bubble_width;

    // Single emoji like 🥕 (~18px) with h_margin=10 must stay compact at 44px, never 120px/140px
    let w_emoji = compute_compact_text_bubble_width(18.0, 0.0, 0.0, 10.0, 420.0);
    assert!(
        (w_emoji - 44.0).abs() < 0.01,
        "Single emoji bubble must be 44px wide, got {w_emoji}"
    );

    // Medium text expands naturally to text_w + 4 + 2*h_margin
    let w_med = compute_compact_text_bubble_width(200.0, 0.0, 0.0, 10.0, 420.0);
    assert!(
        (w_med - 224.0).abs() < 0.01,
        "Medium text bubble should be 224px, got {w_med}"
    );

    // Legacy ts_min_w must be completely removed from messages.rs
    let src = std::fs::read_to_string("src/gui/messages.rs").expect("must read src/gui/messages.rs");
    assert!(
        !src.contains("ts_min_w"),
        "Legacy ts_min_w must not inflate short text bubbles now that time pills render outside"
    );
}

#[test]
fn phase12_linux_update_frame_param_and_pages_enablement_guards() {
    let gui_src = std::fs::read_to_string("src/gui.rs").expect("must read src/gui.rs");
    assert!(
        gui_src.contains("fn update_frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)"),
        "update_frame must name parameter `frame` so #[cfg(target_os = \"linux\")] on_ui_frame(ctx, frame) compiles"
    );
    assert!(
        !gui_src.contains("if cfg!(windows) {"),
        "Windows-only notification dispatch must use #[cfg(target_os = \"windows\")], never runtime if cfg!(windows)"
    );
    let worker_src =
        std::fs::read_to_string("src/gui/worker.rs").expect("must read src/gui/worker.rs");
    let linux_pkg_fn = worker_src
        .split("async fn update_linux_package(")
        .nth(1)
        .and_then(|s| s.split(") -> Result<bool, String>").next())
        .expect("must locate update_linux_package signature");
    assert!(
        linux_pkg_fn.contains("ctx: &RepaintWakeup"),
        "update_linux_package must accept ctx: &RepaintWakeup to match apply_github_release_update"
    );
    let pages_yml = std::fs::read_to_string(".github/workflows/pages.yml")
        .expect("must read .github/workflows/pages.yml");
    assert!(
        pages_yml.contains("enablement: true") && pages_yml.contains("workflow_dispatch:"),
        "pages.yml must keep workflow_dispatch and configure-pages enablement: true"
    );
}
