use grabber_v3_lib::core::credentials::{
    count_stored_cookies, import_netscape_cookie_file, remove_stored_cookie_file,
    validate_netscape_cookie_text,
};
use grabber_v3_lib::core::diagnostics::{
    write_redacted_diagnostics_bundle, DiagnosticBundle, DiagnosticLogger, DiagnosticTaskSummary,
};
use grabber_v3_lib::core::scheduler::is_within_schedule_window;
use grabber_v3_lib::core::security::{
    ensure_path_inside_root, redact_secrets, render_output_template, validate_custom_format_expr,
    validate_proxy_config, OutputTemplateTokens,
};
use grabber_v3_lib::db::repository::{
    load_advanced_settings, load_simple_settings, save_advanced_settings, save_simple_settings,
    AdvancedSettings, CoreStatusSnapshot, OutputKind, SimpleSettings,
};
use grabber_v3_lib::db::Database;
use grabber_v3_lib::engines::converter::{run_ffmpeg_conversion, ConversionPreset};
use grabber_v3_lib::engines::direct::{download_direct, inspect_direct, StreamHeaders};
use grabber_v3_lib::engines::promote_verified_file_with_template;
use grabber_v3_lib::engines::tools_mgr::ToolsManager;
use grabber_v3_lib::engines::ytdlp::{
    build_ytdlp_download_args_with_options, YtdlpDownloadParams, YtdlpRuntimeOptions,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

#[test]
fn simple_and_advanced_modes_preserve_each_other_across_switches() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(dir.path()).unwrap();

    let mut adv = AdvancedSettings {
        speed_limit_kbps: 2048,
        max_concurrent_downloads: 4,
        custom_format_expr: "bv*[height<=1440]+ba/b".into(),
        proxy_enabled: true,
        proxy_scheme: "socks5".into(),
        proxy_host: "127.0.0.1".into(),
        proxy_port: 1080,
        embed_metadata: true,
        ..AdvancedSettings::default()
    };
    save_advanced_settings(&db, &adv).unwrap();

    let mut simple = SimpleSettings {
        ui_mode: "simple".into(),
        accent_color: "teal".into(),
        ..SimpleSettings::default()
    };
    save_simple_settings(&db, &simple).unwrap();

    // Switch back to Advanced -> custom advanced settings must remain completely intact!
    simple.ui_mode = "advanced".into();
    save_simple_settings(&db, &simple).unwrap();

    let loaded_simple = load_simple_settings(&db, "C:\\Downloads").unwrap();
    let loaded_adv = load_advanced_settings(&db).unwrap();
    assert_eq!(loaded_simple.ui_mode, "advanced");
    assert_eq!(loaded_simple.accent_color, "teal");
    assert_eq!(loaded_adv.speed_limit_kbps, 2048);
    assert_eq!(loaded_adv.max_concurrent_downloads, 4);
    assert_eq!(loaded_adv.custom_format_expr, "bv*[height<=1440]+ba/b");
    assert_eq!(loaded_adv.proxy_port, 1080);

    adv.speed_limit_kbps = 0;
    save_advanced_settings(&db, &adv).unwrap();
    assert_eq!(load_advanced_settings(&db).unwrap().speed_limit_kbps, 0);
}

#[test]
fn cookies_validation_wipe_and_windows_credential_manager_roundtrip() {
    let dir = TempDir::new().unwrap();
    let secrets_dir = dir.path().join("secrets");

    assert!(validate_netscape_cookie_text("<html>not cookies</html>").is_err());
    assert!(validate_netscape_cookie_text("{\"token\": \"secret\"}").is_err());
    assert!(validate_netscape_cookie_text("").is_err());

    let valid_cookies = concat!(
        "# Netscape HTTP Cookie File\n",
        ".youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\tabcdef123456\n",
        "#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t1900000000\tHSID\txyz98765\n"
    );
    let src_file = dir.path().join("cookies_export.txt");
    std::fs::write(&src_file, valid_cookies).unwrap();

    let count = import_netscape_cookie_file(&secrets_dir, &src_file).unwrap();
    assert_eq!(count, 2);
    assert_eq!(count_stored_cookies(&secrets_dir), 2);

    remove_stored_cookie_file(&secrets_dir).unwrap();
    assert_eq!(count_stored_cookies(&secrets_dir), 0);

    // macOS Keychain save -> load -> delete using isolated test target (runs on macOS)
    #[cfg(target_os = "macos")]
    {
        use grabber_v3_lib::core::credentials::{
            delete_proxy_credentials, load_proxy_credentials, save_proxy_credentials,
        };
        let target = format!("GrabberV3:test_proxy_{}", uuid::Uuid::new_v4());
        save_proxy_credentials(&target, "proxy_user", "super_secret_pw!").unwrap();
        let loaded = load_proxy_credentials(&target).unwrap();
        assert_eq!(loaded, ("proxy_user".into(), "super_secret_pw!".into()));
        delete_proxy_credentials(&target).unwrap();
        assert!(load_proxy_credentials(&target).is_none());
    }
}

#[test]
fn proxy_format_validation_ytdlp_args_and_diagnostics_redaction() {
    assert!(validate_proxy_config("http", "127.0.0.1", 8080).is_ok());
    assert!(validate_proxy_config("socks5", "localhost", 1080).is_ok());
    assert!(validate_proxy_config("ftp", "127.0.0.1", 21).is_err());
    assert!(validate_proxy_config("http", "user:pass@127.0.0.1", 8080).is_err());

    assert!(validate_custom_format_expr("bv*[height<=2160]+ba/b").is_ok());
    assert!(validate_custom_format_expr("bestvideo; calc.exe").is_err());
    assert!(validate_custom_format_expr("best | powershell").is_err());

    let dir = TempDir::new().unwrap();
    let cookie_path = dir.path().join("cookies.txt");
    std::fs::write(
        &cookie_path,
        ".youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\t1\n",
    )
    .unwrap();

    let params = YtdlpDownloadParams {
        url: "https://www.youtube.com/watch?v=2PuFyjAs7JA",
        temp_dir: dir.path(),
        ffmpeg_path: None,
        output_kind: OutputKind::Video,
        quality: "2160p",
        format_ext: "mp4",
        save_subtitles: false,
        limit_rate: Some("1024K"),
        socket_timeout_secs: 25,
        extra_args: &["--force-ipv4".into()],
    };
    let opts = YtdlpRuntimeOptions {
        proxy_url: Some("socks5://127.0.0.1:1080".into()),
        cookie_file: Some(cookie_path),
        cookies_from_browser: None,
        custom_format_expr: Some("bv*[height<=1080]+ba/b".into()),
        embed_metadata: true,
        embed_thumbnail: true,
        embed_chapters: true,
        fragment_concurrency: Some(6),
        audio_bitrate_kbps: Some(256),
    };
    let args = build_ytdlp_download_args_with_options(&params, &opts).unwrap();
    assert!(args
        .windows(2)
        .any(|w| w == ["--proxy", "socks5://127.0.0.1:1080"]));
    assert!(args.windows(2).any(|w| w == ["--limit-rate", "1024K"]));
    assert!(args.windows(2).any(|w| w == ["-N", "6"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["-f", "bv*[height<=1080]+ba/b"]));
    assert!(args.contains(&"--embed-metadata".to_string()));
    assert!(args.contains(&"--embed-chapters".to_string()));
    assert_eq!(args[args.len() - 2], "--");

    let logger = DiagnosticLogger::new(dir.path().join("logs"));
    logger.record(
        "ERROR",
        "network",
        Some("t-1"),
        "Proxy failed on http://alice:topsecretpw@proxy.local:8080 with Cookie=session=abc123",
    );
    let recent = logger.list_recent(10);
    assert_eq!(recent.len(), 1);
    assert!(!recent[0].message.contains("topsecretpw"));
    assert!(!recent[0].message.contains("abc123"));
    assert!(recent[0].message.contains("[REDACTED]"));

    let bundle_path = dir.path().join("diag.json");
    let bundle = DiagnosticBundle {
        exported_at_utc: "2026-12-26T00:00:00Z".into(),
        app_version: "3.0.0",
        os: "windows",
        arch: "x86_64",
        core: CoreStatusSnapshot {
            app_version: "3.0.0".into(),
            db_path: "grabber.db".into(),
            task_count: 1,
        },
        ytdlp_present: true,
        ffmpeg_present: true,
        ffprobe_present: true,
        advanced_settings_redacted: AdvancedSettings::default(),
        task_summary: vec![DiagnosticTaskSummary {
            id: "t-1".into(),
            state: "failed".into(),
            engine: "ytdlp".into(),
            output_kind: "video".into(),
            quality: "1080p".into(),
            format_ext: "mp4".into(),
            error_code: Some("net".into()),
            error_message: Some(redact_secrets("https://bob:secret99@proxy.test/")),
            error_details: None,
        }],
        recent_logs: recent,
    };
    write_redacted_diagnostics_bundle(&bundle_path, &bundle).unwrap();
    let written = std::fs::read_to_string(&bundle_path).unwrap();
    assert!(!written.contains("topsecretpw"));
    assert!(!written.contains("secret99"));
}

#[test]
fn output_template_sanitizes_malicious_metadata_inside_save_dir() {
    let dir = TempDir::new().unwrap();
    let save_dir = dir.path().join("Downloads");
    std::fs::create_dir_all(&save_dir).unwrap();

    let src_file = dir.path().join("verified.mp4");
    std::fs::write(&src_file, b"mp4bytes").unwrap();

    let tokens = OutputTemplateTokens {
        title: "../../CON",
        uploader: "..\\..\\Windows\\System32",
        date: "2026-12-26",
        video_id: "vid1",
        playlist: "../evil/playlist",
        index: "01",
        resolution: "2160p",
    };

    let (folders, stem) =
        render_output_template("{playlist}/{uploader}/{index} - {title}", &tokens);
    assert!(!folders.iter().any(|s| s.contains("..")));
    assert!(!stem.contains(".."));

    let promoted = promote_verified_file_with_template(
        &src_file,
        &save_dir,
        "{playlist}/{uploader}/{index} - {title}",
        &tokens,
        "mp4",
    )
    .unwrap();
    assert!(promoted.is_file());
    ensure_path_inside_root(&promoted, &save_dir).expect("promoted path must stay inside save_dir");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_http_speed_limiter_constrains_throughput() {
    let payload = vec![b'Z'; 256 * 1024]; // 256 KB
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let payload_clone = payload.clone();

    std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            if req.starts_with("HEAD ") {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\r\n",
                    payload_clone.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
            } else {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\r\n",
                    payload_clone.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&payload_clone);
            }
            let _ = stream.flush();
        }
    });

    let dir = TempDir::new().unwrap();
    let part = dir.path().join("throttled.part");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("http://127.0.0.1:{port}/video.mp4");
    let info = inspect_direct(
        &client,
        &url,
        &StreamHeaders::default(),
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    // Limit to 128 KB/s for 256 KB -> should take noticeable time (> 700 ms) rather than instant <50ms localhost copy!
    let start = Instant::now();
    let (bytes, _) = download_direct(
        &client,
        &info,
        &part,
        &StreamHeaders::default(),
        CancellationToken::new(),
        || 128 * 1024,
        |_| {},
    )
    .await
    .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(bytes, 256 * 1024);
    assert!(
        elapsed >= Duration::from_millis(600),
        "expected throttled transfer >= 600ms, got {:?}",
        elapsed
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ffmpeg_media_converter_converts_and_preserves_original() {
    let tools_dir = std::env::temp_dir().join("grabber-v3-e2e-tools");
    let tools = ToolsManager::new(tools_dir, Arc::new(AtomicUsize::new(0)));
    let Some(ffmpeg_bin) = tools.resolve_ffmpeg() else {
        eprintln!("Skipping FFmpeg conversion test: ffmpeg not installed yet.");
        return;
    };
    let ffprobe_bin = tools.resolve_ffprobe();

    let dir = TempDir::new().unwrap();
    let source_mp4 = dir.path().join("sample.mp4");

    // Generate a real 1-second silent color+tone MP4 clip using FFmpeg
    let gen = std::process::Command::new(&ffmpeg_bin)
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=320x240:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&source_mp4)
        .output()
        .unwrap();
    assert!(gen.status.success(), "FFmpeg synthetic clip failed");
    let orig_bytes = std::fs::read(&source_mp4).unwrap();

    // Convert video -> MP3 and video -> lossless MKV remux into same folder
    let mp3_res = run_ffmpeg_conversion(
        &ffmpeg_bin,
        ffprobe_bin.as_deref(),
        &source_mp4,
        dir.path(),
        ConversionPreset::VideoToMp3,
        192,
    )
    .await
    .unwrap();
    assert!(PathBuf::from(&mp3_res.output_path).is_file());
    assert!(mp3_res.output_path.ends_with(".mp3"));
    assert!(mp3_res.size_bytes > 1000);

    let mkv_res = run_ffmpeg_conversion(
        &ffmpeg_bin,
        ffprobe_bin.as_deref(),
        &source_mp4,
        dir.path(),
        ConversionPreset::RemuxMkv,
        192,
    )
    .await
    .unwrap();
    assert!(PathBuf::from(&mkv_res.output_path).is_file());
    assert!(mkv_res.output_path.ends_with(".mkv"));
    assert_ne!(PathBuf::from(&mkv_res.output_path), source_mp4);

    // Original source file must remain byte-for-byte untouched!
    assert_eq!(std::fs::read(&source_mp4).unwrap(), orig_bytes);
}

#[test]
fn schedule_window_evaluation_supports_overnight_and_weekdays() {
    // Daytime window 09:00..17:00
    assert!(is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[],
        1,
        10 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "09:00",
        "17:00",
        &[],
        1,
        18 * 60
    ));

    // Overnight window 23:00..06:00
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[],
        2,
        23 * 60 + 30
    ));
    assert!(is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[],
        2,
        2 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "23:00",
        "06:00",
        &[],
        2,
        12 * 60
    ));

    // Day-of-week filter: Monday (1) & Wednesday (3)
    assert!(is_within_schedule_window(
        true,
        "00:00",
        "23:59",
        &[1, 3],
        3,
        12 * 60
    ));
    assert!(!is_within_schedule_window(
        true,
        "00:00",
        "23:59",
        &[1, 3],
        0,
        12 * 60
    ));
}
