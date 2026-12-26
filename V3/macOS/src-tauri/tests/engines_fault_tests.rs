use grabber_v3_lib::core::state_machine::TaskState;
use grabber_v3_lib::core::task_manager::{
    AddTaskInput, CoreEvent, EventSink, TaskManager, TaskManagerConfig,
};
use grabber_v3_lib::db::repository::{EngineKind, OutputKind};
use grabber_v3_lib::db::Database;
use grabber_v3_lib::engines::direct::{
    download_direct, inspect_direct, is_direct_media_url, DirectError, StreamHeaders,
};
use grabber_v3_lib::engines::hls::{
    build_hls_ffmpeg_args, classify_ffmpeg_error, has_segment_failure, inspect_hls, is_hls_url,
    parse_playlist, pick_container, quality_labels, select_variant, FfProgressParser, HlsErrorKind,
};
use grabber_v3_lib::engines::probe::{
    effective_format_height, height_to_label, verify_completed_output, ProbeError,
    VerifyExpectations,
};
use grabber_v3_lib::engines::tools_mgr::{
    build_http_client_no_proxy, parse_sha256_sums, sha256_file, ToolError, ToolsManager,
    FFMPEG_BINARY_NAME, FFPROBE_BINARY_NAME,
};
use grabber_v3_lib::engines::ytdlp::{
    build_format_sort, build_ytdlp_download_args, canonicalize_url, classify_ytdlp_error,
    parse_progress_template, quality_to_height, YtdlpDownloadParams,
};
use grabber_v3_lib::engines::RealDownloadExecutor;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

struct RecordingSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl RecordingSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
        })
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn compile_rust_test_exe(dir: &Path, name: &str, source: &str) -> PathBuf {
    let src_path = dir.join(format!("{name}.rs"));
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let exe_path = dir.join(exe_name);
    fs::write(&src_path, source).unwrap();
    let out = Command::new("rustc")
        .arg("-O")
        .arg(&src_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("rustc must be available in test environment");
    assert!(
        out.status.success(),
        "failed to compile test binary {name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe_path
}

#[test]
fn sqlite_backup_creates_no_wal_or_shm_sidecars() {
    let dir = TempDir::new().unwrap();
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    for _ in 0..3 {
        db.create_backup().unwrap();
    }
    let entries: Vec<String> = fs::read_dir(db.backup_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(!entries.is_empty());
    for name in &entries {
        assert!(
            name.ends_with(".db.bak"),
            "unexpected backup or sidecar file left in backups/: {name}"
        );
        assert!(!name.contains("-wal") && !name.contains("-shm") && !name.contains(".tmp"));
    }
}

#[tokio::test]
async fn tool_checksum_validation_active_job_lock_and_rollback() {
    let dir = TempDir::new().unwrap();
    let tools_dir = dir.path().join("tools");
    let active_jobs = Arc::new(AtomicUsize::new(0));
    let mgr = ToolsManager::new(tools_dir.clone(), Arc::clone(&active_jobs));

    let v1_bytes = b"FAKE-YTDLP-V1-BINARY-PAYLOAD".to_vec();
    let v2_bytes = b"FAKE-YTDLP-V2-BINARY-PAYLOAD-NEWER".to_vec();
    let v1_sha = sha256_hex(&v1_bytes);
    let v2_sha = sha256_hex(&v2_bytes);

    // Build a test zip containing bin/ffmpeg.exe, bin/ffprobe.exe, and a Zip-Slip traversal entry
    let zip_bytes = {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file(format!("ffmpeg-9.1/bin/{FFMPEG_BINARY_NAME}"), opts)
                .unwrap();
            zw.write_all(b"FAKE-FFMPEG-9.1").unwrap();
            zw.start_file(format!("ffmpeg-9.1/bin/{FFPROBE_BINARY_NAME}"), opts)
                .unwrap();
            zw.write_all(b"FAKE-FFPROBE-9.1").unwrap();
            zw.start_file("../zip_slip_should_be_ignored.txt", opts)
                .unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    };
    let zip_sha = sha256_hex(&zip_bytes);

    let bin_name = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let v1_sums = format!("{v1_sha}  {bin_name}\n").into_bytes();
    let v2_sums = format!("{v2_sha}  {bin_name}\n").into_bytes();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let v1_b = v1_bytes.clone();
    let v2_b = v2_bytes.clone();
    let z_b = zip_bytes.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let v1_b = v1_b.clone();
            let v2_b = v2_b.clone();
            let v1_s = v1_sums.clone();
            let v2_s = v2_sums.clone();
            let z_b = z_b.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: &[u8] = match path {
                    "/v1/sums" => &v1_s,
                    "/v1/yt-dlp" => &v1_b,
                    "/v1/tampered" => b"TAMPERED-BINARY",
                    "/v2/sums" => &v2_s,
                    "/v2/yt-dlp" => &v2_b,
                    "/ffmpeg.zip" => &z_b,
                    _ => b"not found",
                };
                let status = if body == b"not found" {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body).await;
            });
        }
    });

    let client = build_http_client_no_proxy(10).unwrap();

    // 1. Valid manifest + checksum installs v1 cleanly
    let p1 = mgr
        .install_or_update_ytdlp_from(
            &client,
            &format!("{base}/v1/yt-dlp"),
            &format!("{base}/v1/sums"),
        )
        .await
        .unwrap();
    assert_eq!(fs::read(&p1).unwrap(), v1_bytes);
    assert_eq!(sha256_file(&p1).unwrap(), v1_sha);

    // 2. Tampered binary rejected with ChecksumMismatch, leaving v1 intact
    let err = mgr
        .install_or_update_ytdlp_from(
            &client,
            &format!("{base}/v1/tampered"),
            &format!("{base}/v1/sums"),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::ChecksumMismatch { .. }));
    assert_eq!(fs::read(&p1).unwrap(), v1_bytes);

    // 3. Active-job lock blocks update, rollback, and FFmpeg install (BUG-41)
    active_jobs.store(2, Ordering::SeqCst);
    assert!(matches!(
        mgr.install_or_update_ytdlp_from(
            &client,
            &format!("{base}/v2/yt-dlp"),
            &format!("{base}/v2/sums")
        )
        .await
        .unwrap_err(),
        ToolError::JobsActive(2)
    ));
    assert!(matches!(
        mgr.rollback_ytdlp().unwrap_err(),
        ToolError::JobsActive(2)
    ));
    assert!(matches!(
        mgr.install_pinned_ffmpeg_from(&client, &format!("{base}/ffmpeg.zip"), &zip_sha, "pin-1")
            .await
            .unwrap_err(),
        ToolError::JobsActive(2)
    ));
    active_jobs.store(0, Ordering::SeqCst);

    // 4. Update to v2 and rollback to v1
    mgr.install_or_update_ytdlp_from(
        &client,
        &format!("{base}/v2/yt-dlp"),
        &format!("{base}/v2/sums"),
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&p1).unwrap(), v2_bytes);
    assert!(mgr.ytdlp_prev_path().is_file());

    mgr.rollback_ytdlp().unwrap();
    assert_eq!(fs::read(&p1).unwrap(), v1_bytes);

    // 5. Pinned FFmpeg: wrong checksum rejected, valid checksum extracts safely without Zip-Slip
    let bad_ff = mgr
        .install_pinned_ffmpeg_from(
            &client,
            &format!("{base}/ffmpeg.zip"),
            &"0".repeat(64),
            "pin-1",
        )
        .await
        .unwrap_err();
    assert!(matches!(bad_ff, ToolError::ChecksumMismatch { .. }));

    let (ff, fp) = mgr
        .install_pinned_ffmpeg_from(&client, &format!("{base}/ffmpeg.zip"), &zip_sha, "gyan-9.1")
        .await
        .unwrap();
    assert_eq!(fs::read(&ff).unwrap(), b"FAKE-FFMPEG-9.1");
    assert_eq!(fs::read(&fp).unwrap(), b"FAKE-FFPROBE-9.1");
    assert!(!dir.path().join("zip_slip_should_be_ignored.txt").exists());
    assert_eq!(mgr.status().ffmpeg_pin_id.as_deref(), Some("gyan-9.1"));

    // 6. Manifest parser handles asterisk prefix and ignores comments
    let parsed = parse_sha256_sums(&format!("# comment\n{v1_sha} *{bin_name}\n"), bin_name);
    assert_eq!(parsed.as_deref(), Some(v1_sha.as_str()));
}

#[tokio::test]
async fn direct_http_real_range_resume_stalepart_and_errors() {
    let dir = TempDir::new().unwrap();
    let payload: Vec<u8> = (0..262_144u32)
        .map(|i| ((i * 31 + 7) % 251) as u8)
        .collect();
    let cut_at = Arc::new(AtomicUsize::new(65_536));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let p_clone = payload.clone();
    let cut_clone = Arc::clone(&cut_at);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let data = p_clone.clone();
            let cut = Arc::clone(&cut_clone);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let method = first_line.split_whitespace().next().unwrap_or("GET");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let range_hdr = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .map(|l| l[6..].trim().to_string());

                if path == "/forbidden.mp4" {
                    let _ = sock
                        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                }
                if path == "/webpage.mp4" {
                    let body = b"<html><body>Not a video</body></html>";
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                    return;
                }

                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    return;
                }

                if let Some(rg) = range_hdr {
                    if let Some(start_str) =
                        rg.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-'))
                    {
                        let start: usize = start_str.parse().unwrap_or(0);
                        if start >= data.len() {
                            let hdr = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\n\r\n", data.len());
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            return;
                        }
                        let slice = &data[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\n\r\n",
                            slice.len(),
                            start,
                            data.len() - 1,
                            data.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                        return;
                    }
                }

                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\n\r\n",
                    data.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let limit = cut.load(Ordering::SeqCst);
                if limit > 0 && limit < data.len() {
                    let _ = sock.write_all(&data[..limit]).await;
                    // Abruptly close socket mid-stream to simulate network drop!
                    return;
                }
                let _ = sock.write_all(&data).await;
            });
        }
    });

    let client = build_http_client_no_proxy(10).unwrap();
    let headers = StreamHeaders::default();

    // Error classifications
    assert!(is_direct_media_url(&format!("{base}/video.mp4?token=123")));
    assert!(!is_direct_media_url(&format!("{base}/master.m3u8")));
    assert!(matches!(
        inspect_direct(
            &client,
            &format!("{base}/forbidden.mp4"),
            &headers,
            Duration::from_secs(5)
        )
        .await
        .unwrap_err(),
        DirectError::Expired { status: 403 }
    ));
    assert!(matches!(
        inspect_direct(
            &client,
            &format!("{base}/webpage.mp4"),
            &headers,
            Duration::from_secs(5)
        )
        .await
        .unwrap_err(),
        DirectError::NotMedia
    ));

    // Real Range resume after premature EOF
    let info = inspect_direct(
        &client,
        &format!("{base}/video.mp4"),
        &headers,
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert!(info.range_supported);
    assert_eq!(info.size_bytes, Some(payload.len() as u64));

    let part_path = dir.path().join("direct.part");
    let first_err = download_direct(
        &client,
        &info,
        &part_path,
        &headers,
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(first_err.is_retryable());
    assert_eq!(fs::metadata(&part_path).unwrap().len(), 65_536);

    // Disable truncation and resume from exact 65536 offset
    cut_at.store(0, Ordering::SeqCst);
    let (final_bytes, resumed_from) = download_direct(
        &client,
        &info,
        &part_path,
        &headers,
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resumed_from, 65_536);
    assert_eq!(final_bytes, payload.len() as u64);
    assert_eq!(fs::read(&part_path).unwrap(), payload);

    // BUG-02: Stale partial from unrelated link must be discarded, not corrupted
    let stale_part = dir.path().join("stale.part");
    let stale_meta = dir.path().join("stale.part.meta.json");
    fs::write(&stale_part, b"STALE-JUNK-FROM-OLD-VIDEO").unwrap();
    fs::write(
        &stale_meta,
        r#"{"url":"http://other.example/other.mp4","etag":"\"old\"","total_bytes":262144}"#,
    )
    .unwrap();

    let (bytes2, resumed2) = download_direct(
        &client,
        &info,
        &stale_part,
        &headers,
        CancellationToken::new(),
        || 0,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resumed2, 0);
    assert_eq!(bytes2, payload.len() as u64);
    assert_eq!(fs::read(&stale_part).unwrap(), payload);
}

#[tokio::test]
async fn hls_parsing_whitelist_segment_failure_and_ffprobe_verification() {
    // 1. Unit parsing checks
    assert!(is_hls_url("https://cdn.example.com/a/master.m3u8?sig=abc"));
    assert!(!is_hls_url("https://cdn.example.com/a/video.mp4"));

    let master_m3u8 = "#EXTM3U\n\
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\"\n\
1080/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=1500000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\"\n\
720/index.m3u8\n";
    let parsed = parse_playlist(master_m3u8, "https://cdn.example.com/master.m3u8").unwrap();
    assert_eq!(quality_labels(&parsed), vec!["1080p", "720p"]);
    assert!(
        select_variant(&parsed, "2160p").is_none(),
        "must never invent missing 4K quality"
    );
    assert_eq!(select_variant(&parsed, "720p").unwrap().height, 720);

    // DRM & live refusal
    let drm_m3u8 = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://drm\"\n#EXTINF:4,\nseg.ts\n#EXT-X-ENDLIST\n";
    let drm_info = parse_playlist(drm_m3u8, "https://cdn.example.com/drm.m3u8").unwrap();
    assert!(drm_info.encryption.unwrap().drm);

    let live_m3u8 = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nseg.ts\n";
    assert!(
        parse_playlist(live_m3u8, "https://cdn.example.com/live.m3u8")
            .unwrap()
            .live
    );

    // Whitelist & header sanitization
    let dirty_hdrs = StreamHeaders {
        referer: Some("https://allowed.example/".into()),
        user_agent: Some("Bad\r\nInjected: header".into()),
    };
    let args = build_hls_ffmpeg_args(
        "https://cdn.example.com/720/index.m3u8",
        None,
        &dirty_hdrs,
        Path::new("out.mp4.part"),
        pick_container(None, "auto"),
        None,
    );
    assert!(args
        .windows(2)
        .any(|w| w == ["-protocol_whitelist", "http,https,tcp,tls,crypto"]));
    assert!(!args.iter().any(|a| a.contains("Injected")));

    // FFmpeg progress & error classification
    let mut ff_parser = FfProgressParser::default();
    assert!(ff_parser.push("out_time_us=6000000").is_none());
    assert!(ff_parser.push("total_size=1048576").is_none());
    let snap = ff_parser.push("progress=continue").unwrap();
    assert_eq!(snap.out_time_secs, Some(6.0));
    assert_eq!(snap.total_size_bytes, Some(1_048_576));
    assert!(has_segment_failure(
        "[hls] Failed to open segment 3 of playlist"
    ));
    assert!(!classify_ffmpeg_error("Protocol not on whitelist").1);
    assert!(classify_ffmpeg_error("Failed to open segment 2").1);

    // 2. End-to-end HLS fault tests via local HTTP + compiled fake ffmpeg/ffprobe .exe
    let dir = TempDir::new().unwrap();
    let tools_dir = dir.path().join("tools");
    fs::create_dir_all(&tools_dir).unwrap();

    // Fake ffmpeg.exe: simulates segment failure (even exiting 0!) or truncated output or valid output
    let fake_ffmpeg_src = r#"
use std::{env, fs};
fn main() {
    let args: Vec<String> = env::args().collect();
    let out_path = args.last().unwrap();
    let joined = args.join(" ");
    if joined.contains("segfail") {
        eprintln!("[hls @ 000] Failed to open segment 2 of playlist 0");
        std::thread::sleep(std::time::Duration::from_millis(400));
        std::process::exit(0);
    }
    fs::write(out_path, b"FAKE-MP4-BYTES").unwrap();
    println!("out_time_us=12000000");
    println!("total_size=14");
    println!("progress=end");
}
"#;
    let fake_ffprobe_src = r##"
use std::env;
fn main() {
    let args: Vec<String> = env::args().collect();
    let target = args.last().unwrap();
    if target.contains("truncated") {
        println!(r#"{{"streams":[{{"codec_type":"video","codec_name":"h264","width":1280,"height":720}}],"format":{{"duration":"4.0","size":"14"}}}}"#);
        return;
    }
    if target.contains("novideo") {
        println!(r#"{{"streams":[{{"codec_type":"audio","codec_name":"aac"}}],"format":{{"duration":"12.0","size":"14"}}}}"#);
        return;
    }
    println!(r#"{{"streams":[{{"codec_type":"video","codec_name":"h264","width":1280,"height":720}},{{"codec_type":"audio","codec_name":"aac"}}],"format":{{"duration":"12.0","size":"14"}}}}"#);
}
"##;
    let ff_bin = compile_rust_test_exe(&tools_dir, "ffmpeg", fake_ffmpeg_src);
    let fp_bin = compile_rust_test_exe(&tools_dir, "ffprobe", fake_ffprobe_src);
    assert!(ff_bin.is_file() && fp_bin.is_file());

    // Verify FFprobe enforcement directly
    let empty_file = dir.path().join("empty.mp4");
    fs::write(&empty_file, b"").unwrap();
    assert!(matches!(
        verify_completed_output(Some(&fp_bin), &empty_file, VerifyExpectations::default()).await,
        Err(ProbeError::EmptyFile)
    ));

    let truncated_file = dir.path().join("truncated.mp4");
    fs::write(&truncated_file, b"FAKE-MP4-BYTES").unwrap();
    assert!(matches!(
        verify_completed_output(
            Some(&fp_bin),
            &truncated_file,
            VerifyExpectations {
                want_video: true,
                want_audio: false,
                expected_duration_secs: Some(12.0),
                min_duration_ratio: 0.95,
            }
        )
        .await,
        Err(ProbeError::IncompleteDuration { .. })
    ));

    let novideo_file = dir.path().join("novideo.mp4");
    fs::write(&novideo_file, b"FAKE-MP4-BYTES").unwrap();
    assert!(matches!(
        verify_completed_output(
            Some(&fp_bin),
            &novideo_file,
            VerifyExpectations {
                want_video: true,
                want_audio: true,
                expected_duration_secs: None,
                min_duration_ratio: 0.95,
            }
        )
        .await,
        Err(ProbeError::MissingVideoStream)
    ));

    // Start local HLS playlist server
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = match path {
                    "/segfail.m3u8" | "/ok.m3u8" => {
                        "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\ns1.ts\n#EXTINF:6.0,\ns2.ts\n#EXT-X-ENDLIST\n"
                    }
                    "/drm.m3u8" => {
                        "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://drm\"\n#EXTINF:4,\ns.ts\n#EXT-X-ENDLIST\n"
                    }
                    _ => "not found",
                };
                let status = if body == "not found" {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body.as_bytes()).await;
            });
        }
    });

    let client = build_http_client_no_proxy(10).unwrap();
    assert_eq!(
        inspect_hls(
            &client,
            &format!("{base}/drm.m3u8"),
            &StreamHeaders::default(),
            Duration::from_secs(5)
        )
        .await
        .unwrap_err()
        .kind,
        HlsErrorKind::Drm
    );

    // Run TaskManager + RealDownloadExecutor on segfail.m3u8 -> must FAIL, never report Completed!
    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let tools = ToolsManager::new(tools_dir, Arc::new(AtomicUsize::new(0)));
    let exec = Arc::new(RealDownloadExecutor::with_client(
        tools,
        build_http_client_no_proxy(10).unwrap(),
    ));
    let mut cfg = TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save"));
    cfg.watchdog.stall_timeout = Duration::from_secs(10);
    let mgr = TaskManager::new(db, sink, exec, cfg).unwrap();
    mgr.start_scheduler();

    let segfail_task = mgr
        .add_task(AddTaskInput {
            raw_url: &format!("{base}/segfail.m3u8"),
            title_hint: Some("SegFail HLS"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Hls,
            quality: "Best available",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    // Wait briefly until segfail_task is actively Downloading, then confirm active HLS Pause is rejected
    let active_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < active_deadline {
        if mgr.get_task(&segfail_task.id).unwrap().state == TaskState::Downloading {
            assert!(
                mgr.pause_task(&segfail_task.id).is_err(),
                "Active FFmpeg HLS downloads must reject Pause with clear explanation"
            );
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Wait for retries to exhaust -> must land on Failed, never Completed
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        if mgr.get_task(&segfail_task.id).unwrap().state == TaskState::Failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        mgr.get_task(&segfail_task.id).unwrap().state,
        TaskState::Failed
    );
    assert!(!dir.path().join("save").join("SegFail HLS.mp4").exists());

    // Valid HLS completes & passes FFprobe verification
    let ok_task = mgr
        .add_task(AddTaskInput {
            raw_url: &format!("{base}/ok.m3u8"),
            title_hint: Some("Valid HLS"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Hls,
            quality: "Best available",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let dl2 = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < dl2 {
        if mgr.get_task(&ok_task.id).unwrap().state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let done = mgr.get_task(&ok_task.id).unwrap();
    assert_eq!(done.state, TaskState::Completed);
    assert!(Path::new(done.final_path.as_ref().unwrap()).exists());

    mgr.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ytdlp_args_continuation_and_same_title_isolation() {
    // 1. Unit checks for URL canonicalization, resolution-first sort, safe args, progress & error classification
    let c = canonicalize_url("https://youtu.be/dQw4w9WgXcQ?si=tracker123");
    assert_eq!(c.video_id, "dQw4w9WgXcQ");
    assert_eq!(
        c.canonical_url,
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
    );

    assert_eq!(quality_to_height("8K"), Some(4320));
    assert_eq!(quality_to_height("4K"), Some(2160));
    assert_eq!(quality_to_height("Best available"), None);
    assert_eq!(effective_format_height(2160, 3840), 2160);
    assert_eq!(height_to_label(2160), "4K");

    let sort = build_format_sort(Some(2160), "mp4");
    assert!(sort.starts_with("res:2160,"));

    let dir = TempDir::new().unwrap();
    let tools_dir = dir.path().join("tools");
    fs::create_dir_all(&tools_dir).unwrap();

    let args = build_ytdlp_download_args(&YtdlpDownloadParams {
        url: "https://www.youtube.com/watch?v=abc123",
        temp_dir: dir.path(),
        ffmpeg_path: None,
        output_kind: OutputKind::Video,
        quality: "4K",
        format_ext: "mp4",
        save_subtitles: false,
        limit_rate: None,
        socket_timeout_secs: 30,
        extra_args: &["--embed-metadata".into()],
    })
    .unwrap();
    assert!(args.contains(&"--continue".to_string()));
    assert!(args
        .windows(2)
        .any(|w| w == ["--", "https://www.youtube.com/watch?v=abc123"]));
    assert!(build_ytdlp_download_args(&YtdlpDownloadParams {
        url: "--exec=calc",
        temp_dir: dir.path(),
        ffmpeg_path: None,
        output_kind: OutputKind::Video,
        quality: "1080p",
        format_ext: "mp4",
        save_subtitles: false,
        limit_rate: None,
        socket_timeout_secs: 30,
        extra_args: &[],
    })
    .is_err());

    let prog = parse_progress_template("GRABBER_PROG|500|1000|NA|250.5|2").unwrap();
    assert_eq!(prog.downloaded_bytes, 500);
    assert_eq!(prog.total_bytes, Some(1000));
    assert_eq!(prog.speed_bps, 251);
    assert_eq!(prog.eta_secs, Some(2));

    let (_, _, retry_unsup) = classify_ytdlp_error("ERROR: Unsupported URL: https://bad.example");
    assert!(!retry_unsup);
    let (_, _, retry_net) = classify_ytdlp_error("ERROR: unable to download video data: timed out");
    assert!(retry_net);

    // 2. Real subprocess yt-dlp continuation + same-title isolation + permanent error test
    let fake_ytdlp_src = r#"
use std::{env, fs, io::Write, path::PathBuf};
fn main() {
    let args: Vec<String> = env::args().collect();
    let url = args.last().unwrap();
    if url.contains("unsupported") {
        eprintln!("ERROR: Unsupported URL: {}", url);
        std::process::exit(1);
    }
    let out_idx = args.iter().position(|a| a == "-o").unwrap();
    let out_tmpl = PathBuf::from(&args[out_idx + 1]);
    let temp_dir = out_tmpl.parent().unwrap();
    let part = temp_dir.join("vid.mp4.part");
    let final_temp = temp_dir.join("vid.mp4");
    if url.contains("resumable") && !part.exists() {
        fs::write(&part, b"YTDLP-PART1-").unwrap();
        println!("GRABBER_PROG|12|24|24|1200|1");
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
    let mut existing = if part.exists() { fs::read(&part).unwrap() } else { Vec::new() };
    existing.extend_from_slice(b"YTDLP-PART2");
    fs::write(&final_temp, &existing).unwrap();
    let _ = fs::remove_file(&part);
    println!("GRABBER_FILEPATH:{}", final_temp.display());
}
"#;
    let fake_ffprobe_src = r##"
fn main() {
    println!(r#"{{"streams":[{{"codec_type":"video","codec_name":"h264","width":1920,"height":1080}},{{"codec_type":"audio","codec_name":"aac"}}],"format":{{"duration":"60.0","size":"23"}}}}"#);
}
"##;
    let _yt_bin = compile_rust_test_exe(&tools_dir, "yt-dlp", fake_ytdlp_src);
    let _fp_bin = compile_rust_test_exe(&tools_dir, "ffprobe", fake_ffprobe_src);

    let db = Database::open_or_recover(&dir.path().join("appdata")).unwrap();
    let sink: Arc<dyn EventSink> = RecordingSink::new();
    let tools = ToolsManager::new(tools_dir, Arc::new(AtomicUsize::new(0)));
    let exec = Arc::new(RealDownloadExecutor::with_client(
        tools,
        build_http_client_no_proxy(10).unwrap(),
    ));
    let mgr = TaskManager::new(
        db,
        sink,
        exec,
        TaskManagerConfig::new(dir.path().join("temp"), dir.path().join("save")),
    )
    .unwrap();
    mgr.start_scheduler();

    // A. Permanent error is NOT retried indefinitely (BUG-28)
    let bad = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/unsupported",
            title_hint: Some("Bad Link"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "1080p",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    // B. Pause + Resume with yt-dlp --continue preserving partial data + same-title collision (BUG-01)
    let t1 = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/resumable-a",
            title_hint: Some("Same Title"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "1080p",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let part1 = PathBuf::from(&t1.temp_dir).join("vid.mp4.part");
    let wait_p1 = tokio::time::Instant::now() + Duration::from_secs(10);
    while !part1.exists() && tokio::time::Instant::now() < wait_p1 {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        part1.exists(),
        "yt-dlp must write partial file before pause"
    );

    let paused = mgr.pause_task(&t1.id).unwrap();
    assert_eq!(paused.state, TaskState::Paused);
    assert_eq!(fs::read(&part1).unwrap(), b"YTDLP-PART1-");

    mgr.resume_task(&t1.id).unwrap();

    let t2 = mgr
        .add_task(AddTaskInput {
            raw_url: "https://example.com/fast-b",
            title_hint: Some("Same Title"),
            output_kind: OutputKind::Video,
            engine: EngineKind::Ytdlp,
            quality: "1080p",
            save_dir: None,
            initial_state: TaskState::Queued,
            playlist_group_id: None,
            playlist_index: None,
        })
        .unwrap();

    let done_dl = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < done_dl {
        let s1 = mgr.get_task(&t1.id).unwrap().state;
        let s2 = mgr.get_task(&t2.id).unwrap().state;
        let sb = mgr.get_task(&bad.id).unwrap().state;
        if s1 == TaskState::Completed && s2 == TaskState::Completed && sb == TaskState::Failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let r_bad = mgr.get_task(&bad.id).unwrap();
    assert_eq!(r_bad.state, TaskState::Failed);
    assert_eq!(
        r_bad.attempt_count, 0,
        "permanent Unsupported URL must not retry"
    );

    let r1 = mgr.get_task(&t1.id).unwrap();
    let r2 = mgr.get_task(&t2.id).unwrap();
    assert_eq!(r1.state, TaskState::Completed);
    assert_eq!(r2.state, TaskState::Completed);
    assert_ne!(
        r1.final_path, r2.final_path,
        "same-title videos must produce two distinct files"
    );
    assert_eq!(
        fs::read(r1.final_path.as_ref().unwrap()).unwrap(),
        b"YTDLP-PART1-YTDLP-PART2"
    );
    assert_eq!(
        fs::read(r2.final_path.as_ref().unwrap()).unwrap(),
        b"YTDLP-PART2"
    );

    mgr.shutdown();
}
