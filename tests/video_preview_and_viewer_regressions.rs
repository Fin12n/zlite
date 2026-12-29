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
    sess.pause();
    sess.play();
    sess.seek(0.0);
    std::thread::sleep(std::time::Duration::from_millis(80));
    sess.stop();

    let _ = std::fs::remove_file(&tmp_path);
}
