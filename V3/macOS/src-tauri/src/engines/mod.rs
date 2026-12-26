pub mod converter;
pub mod direct;
pub mod hls;
pub mod probe;
pub mod tools_mgr;
pub mod ytdlp;

use crate::core::credentials::{
    load_proxy_credentials, secrets_cookie_path, DEFAULT_PROXY_CRED_TARGET,
};
use crate::core::security::{
    ensure_path_inside_root, redact_secrets, render_output_template, sanitize_filename_stem,
    validate_proxy_config, OutputTemplateTokens,
};
use crate::core::task_manager::{BoxFuture, ExecutionContext, ExecutionOutcome, TaskExecutor};
use crate::db::repository::{
    get_playlist_group_title, AdvancedSettings, EngineKind, LinkMetadata, OutputKind,
    QualityOptionMeta, TaskRecord,
};
use crate::db::Database;
use direct::{download_direct, inspect_direct, is_direct_media_url, StreamHeaders};
use hls::{
    build_hls_ffmpeg_args, classify_ffmpeg_error, inspect_hls, is_hls_url, pick_audio_track,
    pick_container, quality_labels, run_ffmpeg_hls, select_variant, HlsContainer, PlaylistKind,
};
use probe::{height_to_label, verify_completed_output, VerifyExpectations};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tools_mgr::{
    build_http_client, build_http_client_with_proxy, ToolsManager, FFMPEG_BINARY_NAME,
    YTDLP_BINARY_NAME,
};
use uuid::Uuid;
use ytdlp::{
    quality_to_height, run_ytdlp_check_with_options, run_ytdlp_download_with_options,
    YtdlpDownloadParams, YtdlpRuntimeOptions,
};

static PROMOTE_LOCK: Mutex<()> = Mutex::new(());

/// Chooses the appropriate download engine from a URL when none is forced.
pub fn detect_engine_for_url(url: &str) -> EngineKind {
    if is_hls_url(url) {
        EngineKind::Hls
    } else if is_direct_media_url(url) {
        EngineKind::Direct
    } else {
        EngineKind::Ytdlp
    }
}

/// Resolves a collision-free output path in `save_dir` and moves the verified file
/// from temp storage into `save_dir` atomically (serialized against concurrent completions
/// so two same-title videos can never overwrite each other).
pub fn promote_verified_file(
    verified_temp_file: &Path,
    save_dir: &Path,
    title: &str,
    fallback_ext: &str,
) -> Result<PathBuf, std::io::Error> {
    let _guard = PROMOTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(save_dir)?;
    let ext = verified_temp_file
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or(fallback_ext);
    let stem = sanitize_filename_stem(title);

    let mut dest = save_dir.join(format!("{stem}.{ext}"));
    let mut counter = 2usize;
    loop {
        match OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(placeholder) => {
                drop(placeholder);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                dest = save_dir.join(format!("{stem} ({counter}).{ext}"));
                counter += 1;
            }
            Err(e) => return Err(e),
        }
    }

    if fs::rename(verified_temp_file, &dest).is_err() {
        // Cross-drive move (e.g. C:\AppData -> D:\Videos): stage inside save_dir then rename.
        let stage = save_dir.join(format!(".grabber_stage_{}.tmp", Uuid::new_v4()));
        if let Err(e) = fs::copy(verified_temp_file, &stage) {
            let _ = fs::remove_file(&dest);
            let _ = fs::remove_file(&stage);
            return Err(e);
        }
        if let Err(e) = fs::rename(&stage, &dest) {
            let _ = fs::remove_file(&dest);
            let _ = fs::remove_file(&stage);
            return Err(e);
        }
        let _ = fs::remove_file(verified_temp_file);
    }

    Ok(dest)
}

/// Promotes a verified output file using `output_template` inside `save_dir`, sanitizing every
/// subfolder segment and enforcing `ensure_path_inside_root` so untrusted metadata can never escape.
pub fn promote_verified_file_with_template(
    verified_temp_file: &Path,
    save_dir: &Path,
    template: &str,
    tokens: &OutputTemplateTokens<'_>,
    fallback_ext: &str,
) -> Result<PathBuf, std::io::Error> {
    let (folders, stem) = render_output_template(template, tokens);
    let mut target_dir = save_dir.to_path_buf();
    for seg in folders {
        target_dir.push(seg);
    }
    ensure_path_inside_root(&target_dir, save_dir)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string()))?;
    promote_verified_file(verified_temp_file, &target_dir, &stem, fallback_ext)
}

#[derive(Debug, Clone)]
pub struct EngineRuntimeConfig {
    pub advanced: AdvancedSettings,
    pub secrets_dir: PathBuf,
    pub proxy_cred_target: String,
}

impl Default for EngineRuntimeConfig {
    fn default() -> Self {
        Self {
            advanced: AdvancedSettings::default(),
            secrets_dir: PathBuf::new(),
            proxy_cred_target: DEFAULT_PROXY_CRED_TARGET.to_string(),
        }
    }
}

pub struct RealDownloadExecutor {
    tools: ToolsManager,
    client: Arc<RwLock<reqwest::Client>>,
    runtime: Arc<RwLock<EngineRuntimeConfig>>,
    db: Option<Database>,
}

impl RealDownloadExecutor {
    pub fn new(tools: ToolsManager) -> Result<Self, tools_mgr::ToolError> {
        Self::new_with_runtime(tools, EngineRuntimeConfig::default())
    }

    pub fn new_with_runtime(
        tools: ToolsManager,
        cfg: EngineRuntimeConfig,
    ) -> Result<Self, tools_mgr::ToolError> {
        let client = build_client_from_runtime(&cfg)?;
        Ok(Self {
            tools,
            client: Arc::new(RwLock::new(client)),
            runtime: Arc::new(RwLock::new(cfg)),
            db: None,
        })
    }

    pub fn with_database(mut self, db: Database) -> Self {
        self.db = Some(db);
        self
    }

    pub fn with_client(tools: ToolsManager, client: reqwest::Client) -> Self {
        Self {
            tools,
            client: Arc::new(RwLock::new(client)),
            runtime: Arc::new(RwLock::new(EngineRuntimeConfig::default())),
            db: None,
        }
    }

    fn resolve_playlist_title(&self, task: &TaskRecord) -> Option<String> {
        let gid = task.playlist_group_id.as_deref()?;
        if let Some(db) = &self.db {
            if let Ok(Some(title)) = get_playlist_group_title(db, gid) {
                if !title.trim().is_empty() {
                    return Some(title);
                }
            }
        }
        None
    }

    pub fn update_runtime(&self, next: AdvancedSettings) -> Result<(), String> {
        let updated_cfg = {
            let mut guard = self.runtime.write().unwrap_or_else(|e| e.into_inner());
            guard.advanced = next;
            guard.clone()
        };
        let new_client = build_client_from_runtime(&updated_cfg).map_err(|e| e.to_string())?;
        let mut cguard = self.client.write().unwrap_or_else(|e| e.into_inner());
        *cguard = new_client;
        Ok(())
    }

    pub fn runtime_snapshot(&self) -> EngineRuntimeConfig {
        self.runtime
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn current_client(&self) -> reqwest::Client {
        self.client
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn test_network_connection(
        &self,
        target_url: &str,
    ) -> Result<(u16, u64, String), String> {
        let client = self.current_client();
        let start = Instant::now();
        let resp = client
            .head(target_url)
            .send()
            .await
            .map_err(|e| redact_secrets(&e.to_string()))?;
        let ms = start.elapsed().as_millis() as u64;
        let cfg = self.runtime_snapshot();
        let summary = if cfg.advanced.proxy_enabled && !cfg.advanced.proxy_host.trim().is_empty() {
            format!(
                "Connected via {}://{}:{}",
                cfg.advanced.proxy_scheme, cfg.advanced.proxy_host, cfg.advanced.proxy_port
            )
        } else {
            "Direct connection (no proxy)".to_string()
        };
        Ok((resp.status().as_u16(), ms, summary))
    }
}

fn build_proxy_url_with_creds(cfg: &EngineRuntimeConfig) -> Option<String> {
    if !cfg.advanced.proxy_enabled || cfg.advanced.proxy_host.trim().is_empty() {
        return None;
    }
    let base = validate_proxy_config(
        &cfg.advanced.proxy_scheme,
        &cfg.advanced.proxy_host,
        cfg.advanced.proxy_port,
    )
    .ok()?;
    if let Some((user, pass)) = load_proxy_credentials(&cfg.proxy_cred_target) {
        if !user.trim().is_empty() {
            if let Ok(mut parsed) = url::Url::parse(&base) {
                let _ = parsed.set_username(user.trim());
                let _ = parsed.set_password(Some(&pass));
                return Some(parsed.to_string());
            }
        }
    }
    Some(base)
}

fn build_client_from_runtime(
    cfg: &EngineRuntimeConfig,
) -> Result<reqwest::Client, tools_mgr::ToolError> {
    if !cfg.advanced.proxy_enabled || cfg.advanced.proxy_host.trim().is_empty() {
        return build_http_client(cfg.advanced.connect_timeout_secs);
    }
    let proxy_base = validate_proxy_config(
        &cfg.advanced.proxy_scheme,
        &cfg.advanced.proxy_host,
        cfg.advanced.proxy_port,
    )
    .ok();
    let creds = load_proxy_credentials(&cfg.proxy_cred_target);
    let auth_ref = creds.as_ref().map(|(u, p)| (u.as_str(), p.as_str()));
    build_http_client_with_proxy(
        cfg.advanced.connect_timeout_secs,
        cfg.advanced.read_timeout_secs,
        proxy_base.as_deref(),
        auth_ref,
    )
}

fn build_ytdlp_runtime_opts(cfg: &EngineRuntimeConfig) -> YtdlpRuntimeOptions {
    let adv = &cfg.advanced;
    let cookie_file = if adv.auth_mode == "cookie_file" && !cfg.secrets_dir.as_os_str().is_empty() {
        let p = secrets_cookie_path(&cfg.secrets_dir);
        p.is_file().then_some(p)
    } else {
        None
    };
    let cookies_from_browser = if adv.auth_mode == "browser" && !adv.browser_name.trim().is_empty()
    {
        Some(adv.browser_name.trim().to_string())
    } else {
        None
    };
    YtdlpRuntimeOptions {
        proxy_url: build_proxy_url_with_creds(cfg),
        cookie_file,
        cookies_from_browser,
        custom_format_expr: (!adv.custom_format_expr.trim().is_empty())
            .then(|| adv.custom_format_expr.trim().to_string()),
        embed_metadata: adv.embed_metadata,
        embed_thumbnail: adv.embed_thumbnail,
        embed_chapters: adv.embed_chapters,
        fragment_concurrency: Some(adv.fragment_concurrency),
        audio_bitrate_kbps: Some(adv.audio_bitrate_kbps),
    }
}

pub fn promote_task_output(
    temp_out: &Path,
    save_dir: &Path,
    task: &TaskRecord,
    playlist_title: Option<&str>,
    template: &str,
    fallback_ext: &str,
) -> Result<PathBuf, std::io::Error> {
    if template.trim().is_empty() || template.trim() == "{title}" {
        return promote_verified_file(temp_out, save_dir, &task.title, fallback_ext);
    }
    let meta = task
        .metadata_json
        .as_deref()
        .and_then(|j| serde_json::from_str::<LinkMetadata>(j).ok());
    let video_id = meta
        .as_ref()
        .map(|m| m.canonical_video_id.as_str())
        .unwrap_or("");
    let idx_str = task
        .playlist_index
        .map(|i| format!("{i:02}"))
        .unwrap_or_default();
    let date_str = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let playlist_name = match (task.playlist_group_id.as_deref(), playlist_title) {
        (Some(_), Some(t)) if !t.trim().is_empty() => t.trim(),
        (Some(_), _) => "Playlist",
        (None, _) => "Single Videos",
    };
    let tokens = OutputTemplateTokens {
        title: &task.title,
        uploader: task.uploader.as_deref().unwrap_or(""),
        date: &date_str,
        video_id,
        playlist: playlist_name,
        index: &idx_str,
        resolution: &task.quality,
    };
    promote_verified_file_with_template(temp_out, save_dir, template, &tokens, fallback_ext)
}

impl TaskExecutor for RealDownloadExecutor {
    fn check_link<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            let headers = StreamHeaders::default();
            let client = self.current_client();
            let cfg = self.runtime_snapshot();
            let check_timeout = cfg.advanced.connect_timeout_secs.clamp(5, 120);
            match detect_engine_for_url(&task.url) {
                EngineKind::Hls => match inspect_hls(
                    &client,
                    &task.url,
                    &headers,
                    Duration::from_secs(check_timeout),
                )
                .await
                {
                    Ok(info) => {
                        let dur = info.duration_secs.map(|d| d.round() as i64);
                        let mut quality_options: Vec<QualityOptionMeta> = Vec::new();
                        if !info.variants.is_empty() {
                            for v in &info.variants {
                                let est = info
                                    .duration_secs
                                    .map(|d| ((v.bandwidth as f64 / 8.0) * d).round() as i64);
                                quality_options.push(QualityOptionMeta {
                                    id: if v.height > 0 {
                                        format!("{}p", v.height)
                                    } else {
                                        "best".into()
                                    },
                                    label: v.label.clone(),
                                    height: if v.height > 0 { Some(v.height) } else { None },
                                    output_kind: if v.audio_only {
                                        OutputKind::Audio
                                    } else {
                                        OutputKind::Video
                                    },
                                    estimate_bytes: est,
                                    format_ext: if v.audio_only {
                                        "m4a".into()
                                    } else {
                                        "mp4".into()
                                    },
                                    estimates_by_ext: BTreeMap::new(),
                                });
                            }
                        } else {
                            quality_options.push(QualityOptionMeta {
                                id: "best".into(),
                                label: "Best available".into(),
                                height: None,
                                output_kind: OutputKind::Video,
                                estimate_bytes: None,
                                format_ext: "mp4".into(),
                                estimates_by_ext: BTreeMap::new(),
                            });
                        }
                        let meta = LinkMetadata {
                            quality_options,
                            platform: "hls".into(),
                            ..LinkMetadata::default()
                        };
                        ExecutionOutcome::CheckedReady {
                            title: None,
                            uploader: None,
                            thumbnail_url: None,
                            duration_secs: dur,
                            metadata_json: serde_json::to_string(&meta).ok(),
                        }
                    }
                    Err(e) => ExecutionOutcome::Failed {
                        code: "hls_check_failed".into(),
                        message: redact_secrets(&e.to_string()),
                        details: String::new(),
                        retryable: e.is_retryable(),
                    },
                },
                EngineKind::Direct => {
                    match inspect_direct(
                        &client,
                        &task.url,
                        &headers,
                        Duration::from_secs(check_timeout),
                    )
                    .await
                    {
                        Ok(info) => {
                            let stem = info
                                .filename
                                .rsplit_once('.')
                                .map(|(s, _)| s.to_string())
                                .unwrap_or(info.filename);
                            let kind = if info.is_audio {
                                OutputKind::Audio
                            } else {
                                OutputKind::Video
                            };
                            let meta = LinkMetadata {
                                quality_options: vec![QualityOptionMeta {
                                    id: "best".into(),
                                    label: format!("Original ({})", info.ext.to_uppercase()),
                                    height: None,
                                    output_kind: kind,
                                    estimate_bytes: info.size_bytes.map(|b| b as i64),
                                    format_ext: info.ext.clone(),
                                    estimates_by_ext: BTreeMap::new(),
                                }],
                                platform: "direct".into(),
                                ..LinkMetadata::default()
                            };
                            ExecutionOutcome::CheckedReady {
                                title: Some(stem),
                                uploader: None,
                                thumbnail_url: None,
                                duration_secs: None,
                                metadata_json: serde_json::to_string(&meta).ok(),
                            }
                        }
                        Err(e) => ExecutionOutcome::Failed {
                            code: "direct_check_failed".into(),
                            message: redact_secrets(&e.to_string()),
                            details: String::new(),
                            retryable: e.is_retryable(),
                        },
                    }
                }
                EngineKind::Ytdlp => {
                    let Some(ytdlp_bin) = self.tools.resolve_ytdlp() else {
                        return ExecutionOutcome::Failed {
                            code: "missing_ytdlp".into(),
                            message: "A required tool (yt-dlp) is missing. Click Repair tools to install it.".into(),
                            details: format!(
                                "Neither managed {YTDLP_BINARY_NAME} nor a working system yt-dlp binary was found."
                            ),
                            retryable: false,
                        };
                    };
                    let ytdlp_opts = build_ytdlp_runtime_opts(&cfg);
                    let res = run_ytdlp_check_with_options(
                        &ytdlp_bin,
                        &task.url,
                        check_timeout.max(30),
                        &ytdlp_opts,
                        ctx.cancel_token.clone(),
                        |p| ctx.register_process(p),
                    )
                    .await;
                    ctx.unregister_process();
                    match res {
                        Ok(info) => ExecutionOutcome::CheckedReady {
                            title: info.title,
                            uploader: info.uploader,
                            thumbnail_url: info.thumbnail_url,
                            duration_secs: info.duration_secs,
                            metadata_json: serde_json::to_string(&info.metadata).ok(),
                        },
                        Err((code, message, details, retryable)) => ExecutionOutcome::Failed {
                            code,
                            message: redact_secrets(&message),
                            details: redact_secrets(&details),
                            retryable,
                        },
                    }
                }
            }
        })
    }

    fn run_download<'a>(
        &'a self,
        ctx: ExecutionContext,
        task: TaskRecord,
    ) -> BoxFuture<'a, ExecutionOutcome> {
        Box::pin(async move {
            let temp_dir = PathBuf::from(&task.temp_dir);
            if let Err(e) = fs::create_dir_all(&temp_dir) {
                return ExecutionOutcome::Failed {
                    code: "temp_dir_error".into(),
                    message: format!("Could not prepare temporary download folder: {e}"),
                    details: String::new(),
                    retryable: false,
                };
            }

            let ffprobe_path = self.tools.resolve_ffprobe();
            let save_dir = PathBuf::from(&task.save_dir);
            let client = self.current_client();
            let cfg = self.runtime_snapshot();
            let tpl = cfg.advanced.output_template.clone();
            let inspect_timeout =
                Duration::from_secs(cfg.advanced.connect_timeout_secs.clamp(5, 120));

            match task.engine {
                EngineKind::Direct => {
                    let headers = StreamHeaders::default();
                    let info =
                        match inspect_direct(&client, &task.url, &headers, inspect_timeout).await {
                            Ok(i) => i,
                            Err(e) => {
                                return ExecutionOutcome::Failed {
                                    code: "direct_inspect_failed".into(),
                                    message: e.to_string(),
                                    details: String::new(),
                                    retryable: e.is_retryable(),
                                };
                            }
                        };
                    let part_path = temp_dir.join("direct.part");
                    let runtime_handle = Arc::clone(&self.runtime);
                    let dl_res = download_direct(
                        &client,
                        &info,
                        &part_path,
                        &headers,
                        ctx.cancel_token.clone(),
                        move || {
                            runtime_handle
                                .read()
                                .map(|c| c.advanced.speed_limit_kbps.saturating_mul(1024))
                                .unwrap_or(0)
                        },
                        |p| {
                            let pct = p
                                .total_bytes
                                .filter(|&t| t > 0)
                                .map(|t| {
                                    ((p.downloaded_bytes as f64 / t as f64) * 100.0)
                                        .clamp(0.0, 99.0)
                                })
                                .unwrap_or(0.0);
                            let eta = p.total_bytes.and_then(|t| {
                                if p.speed_bps > 0 && t > p.downloaded_bytes {
                                    Some((t - p.downloaded_bytes) / p.speed_bps)
                                } else {
                                    None
                                }
                            });
                            ctx.report_progress(
                                pct,
                                p.downloaded_bytes as i64,
                                p.total_bytes.map(|v| v as i64),
                                p.speed_bps as i64,
                                eta.map(|v| v as i64),
                            );
                        },
                    )
                    .await;

                    match dl_res {
                        Ok((bytes, _resumed_from)) => {
                            let _ = ctx.transition_processing();
                            let staged = temp_dir.join(format!("verified.{}", info.ext));
                            if let Err(e) = fs::rename(&part_path, &staged) {
                                return ExecutionOutcome::Failed {
                                    code: "stage_error".into(),
                                    message: e.to_string(),
                                    details: String::new(),
                                    retryable: false,
                                };
                            }
                            let verified = match verify_completed_output(
                                ffprobe_path.as_deref(),
                                &staged,
                                VerifyExpectations::default(),
                            )
                            .await
                            {
                                Ok(v) => v,
                                Err(e) => {
                                    let _ = fs::remove_file(&staged);
                                    return ExecutionOutcome::Failed {
                                        code: "verification_failed".into(),
                                        message: e.to_string(),
                                        details: String::new(),
                                        retryable: false,
                                    };
                                }
                            };
                            if let Some(note) = &verified.verification_note {
                                ctx.record_warning("verification", note);
                            }
                            let playlist_title = self.resolve_playlist_title(&task);
                            match promote_task_output(
                                &staged,
                                &save_dir,
                                &task,
                                playlist_title.as_deref(),
                                &tpl,
                                &info.ext,
                            ) {
                                Ok(final_path) => ExecutionOutcome::DownloadVerified {
                                    final_path: final_path.display().to_string(),
                                    total_bytes: bytes as i64,
                                },
                                Err(e) => ExecutionOutcome::Failed {
                                    code: "move_failed".into(),
                                    message: format!("Could not save file to folder: {e}"),
                                    details: String::new(),
                                    retryable: false,
                                },
                            }
                        }
                        Err(direct::DirectError::Cancelled) => ExecutionOutcome::Cancelled,
                        Err(e) => ExecutionOutcome::Failed {
                            code: "direct_download_failed".into(),
                            message: redact_secrets(&e.to_string()),
                            details: String::new(),
                            retryable: e.is_retryable(),
                        },
                    }
                }
                EngineKind::Hls => {
                    let Some(ffmpeg_bin) = self.tools.resolve_ffmpeg() else {
                        return ExecutionOutcome::Failed {
                            code: "missing_ffmpeg".into(),
                            message: "FFmpeg is not installed yet. Repair tools in Settings to download streams.".into(),
                            details: String::new(),
                            retryable: false,
                        };
                    };
                    let headers = StreamHeaders::default();
                    let info =
                        match inspect_hls(&client, &task.url, &headers, inspect_timeout).await {
                            Ok(i) => i,
                            Err(e) => {
                                return ExecutionOutcome::Failed {
                                    code: "hls_inspect_failed".into(),
                                    message: redact_secrets(&e.to_string()),
                                    details: String::new(),
                                    retryable: e.is_retryable(),
                                };
                            }
                        };
                    let variant = if info.kind == PlaylistKind::Master {
                        let Some(v) = select_variant(&info, &task.quality) else {
                            let avail = quality_labels(&info).join(", ");
                            return ExecutionOutcome::Failed {
                                code: "unavailable_quality".into(),
                                message: format!(
                                    "The quality \"{}\" is not offered (available: {avail}).",
                                    task.quality
                                ),
                                details: String::new(),
                                retryable: false,
                            };
                        };
                        Some(v)
                    } else {
                        None
                    };
                    let audio = variant.and_then(|v| pick_audio_track(&info, v));
                    let mut container = pick_container(variant, &task.format_ext);
                    let video_url = variant.map(|v| v.url.as_str()).unwrap_or(info.url.as_str());
                    let audio_url = audio.and_then(|a| a.uri.as_deref());

                    let part_path = temp_dir.join(format!("hls.{}", container.ext()));
                    let _ = fs::remove_file(&part_path);
                    let args = build_hls_ffmpeg_args(
                        video_url, audio_url, &headers, &part_path, container, None,
                    );
                    let mut run_res = match run_ffmpeg_hls(
                        &ffmpeg_bin,
                        &args,
                        info.duration_secs,
                        ctx.cancel_token.clone(),
                        |p| ctx.register_process(p),
                        |pct, bytes, speed, eta| {
                            ctx.report_progress(
                                pct,
                                bytes as i64,
                                None,
                                speed as i64,
                                eta.map(|v| v as i64),
                            );
                        },
                    )
                    .await
                    {
                        Ok(r) => r,
                        Err(e) => {
                            ctx.unregister_process();
                            return ExecutionOutcome::Failed {
                                code: "ffmpeg_spawn_failed".into(),
                                message: e,
                                details: String::new(),
                                retryable: false,
                            };
                        }
                    };
                    ctx.unregister_process();

                    if run_res.cancelled {
                        return ExecutionOutcome::Cancelled;
                    }

                    // Auto fallback to MKV if MP4 muxer rejected codecs.
                    if !run_res.success
                        && !run_res.segment_failed
                        && container == HlsContainer::Mp4
                        && run_res
                            .stderr
                            .to_ascii_lowercase()
                            .contains("not currently supported in container")
                    {
                        let _ = fs::remove_file(&part_path);
                        container = HlsContainer::Mkv;
                        let mkv_part = temp_dir.join("hls.mkv");
                        let mkv_args = build_hls_ffmpeg_args(
                            video_url, audio_url, &headers, &mkv_part, container, None,
                        );
                        if let Ok(r2) = run_ffmpeg_hls(
                            &ffmpeg_bin,
                            &mkv_args,
                            info.duration_secs,
                            ctx.cancel_token.clone(),
                            |p| ctx.register_process(p),
                            |pct, bytes, speed, eta| {
                                ctx.report_progress(
                                    pct,
                                    bytes as i64,
                                    None,
                                    speed as i64,
                                    eta.map(|v| v as i64),
                                );
                            },
                        )
                        .await
                        {
                            ctx.unregister_process();
                            run_res = r2;
                        }
                    }

                    if !run_res.success {
                        let _ = fs::remove_file(temp_dir.join(format!("hls.{}", container.ext())));
                        let (msg, retryable) = classify_ffmpeg_error(&run_res.stderr);
                        return ExecutionOutcome::Failed {
                            code: "hls_download_failed".into(),
                            message: redact_secrets(&msg),
                            details: redact_secrets(&run_res.stderr),
                            retryable,
                        };
                    }

                    let _ = ctx.transition_processing();
                    let active_part = temp_dir.join(format!("hls.{}", container.ext()));
                    let expect = VerifyExpectations {
                        want_video: !variant.map(|v| v.audio_only).unwrap_or(false),
                        want_audio: false,
                        expected_duration_secs: info.duration_secs,
                        min_duration_ratio: 0.95,
                    };
                    match verify_completed_output(ffprobe_path.as_deref(), &active_part, expect)
                        .await
                    {
                        Ok(actual) => {
                            if let Some(note) = &actual.verification_note {
                                ctx.record_warning("verification", note);
                            }
                            let playlist_title = self.resolve_playlist_title(&task);
                            match promote_task_output(
                                &active_part,
                                &save_dir,
                                &task,
                                playlist_title.as_deref(),
                                &tpl,
                                container.ext(),
                            ) {
                                Ok(final_path) => ExecutionOutcome::DownloadVerified {
                                    final_path: final_path.display().to_string(),
                                    total_bytes: actual.size_bytes as i64,
                                },
                                Err(e) => ExecutionOutcome::Failed {
                                    code: "move_failed".into(),
                                    message: format!("Could not save file to folder: {e}"),
                                    details: String::new(),
                                    retryable: false,
                                },
                            }
                        }
                        Err(e) => {
                            let _ = fs::remove_file(&active_part);
                            ExecutionOutcome::Failed {
                                code: "verification_failed".into(),
                                message: e.to_string(),
                                details: String::new(),
                                retryable: true,
                            }
                        }
                    }
                }
                EngineKind::Ytdlp => {
                    let Some(ytdlp_bin) = self.tools.resolve_ytdlp() else {
                        return ExecutionOutcome::Failed {
                            code: "missing_ytdlp".into(),
                            message: "A required tool (yt-dlp) is missing. Click Repair tools to install it.".into(),
                            details: format!(
                                "Neither managed {YTDLP_BINARY_NAME} nor a working system yt-dlp binary was found."
                            ),
                            retryable: false,
                        };
                    };
                    let ffmpeg_bin = self.tools.resolve_ffmpeg();

                    // Enforce strict quality check when an explicit video resolution is requested (never silently downgrade).
                    if task.output_kind == OutputKind::Video {
                        if let Some(req_h) = quality_to_height(&task.quality) {
                            let avail: Vec<u32> = task
                                .metadata_json
                                .as_deref()
                                .and_then(|j| serde_json::from_str::<LinkMetadata>(j).ok())
                                .map(|m| m.available_heights)
                                .filter(|v| !v.is_empty())
                                .unwrap_or_default();
                            if !avail.is_empty() && !avail.contains(&req_h) {
                                let highest = avail.iter().copied().max().unwrap_or(0);
                                return ExecutionOutcome::Failed {
                                    code: "quality_unavailable".into(),
                                    message: format!(
                                        "{} is not available for this video (highest available: {}).",
                                        height_to_label(req_h),
                                        height_to_label(highest)
                                    ),
                                    details: format!(
                                        "Available resolutions: {}",
                                        avail.iter().map(|h| height_to_label(*h)).collect::<Vec<_>>().join(", ")
                                    ),
                                    retryable: false,
                                };
                            }
                        }
                    }

                    if ffmpeg_bin.is_none()
                        && task.output_kind == OutputKind::Audio
                        && matches!(
                            task.format_ext.to_ascii_lowercase().as_str(),
                            "mp3" | "flac" | "wav"
                        )
                    {
                        return ExecutionOutcome::Failed {
                            code: "missing_ffmpeg".into(),
                            message: "FFmpeg is required to convert audio into this format. Repair tools in Settings.".into(),
                            details: format!("Managed {FFMPEG_BINARY_NAME} is not installed."),
                            retryable: false,
                        };
                    }

                    let limit_str = if cfg.advanced.speed_limit_kbps > 0 {
                        Some(format!("{}K", cfg.advanced.speed_limit_kbps))
                    } else {
                        None
                    };
                    let effective_ext = if cfg.advanced.preferred_merge_container != "auto"
                        && task.output_kind == OutputKind::Video
                        && task.format_ext == "mp4"
                    {
                        cfg.advanced.preferred_merge_container.as_str()
                    } else {
                        task.format_ext.as_str()
                    };
                    let dl_params = YtdlpDownloadParams {
                        url: &task.url,
                        temp_dir: &temp_dir,
                        ffmpeg_path: ffmpeg_bin.as_deref(),
                        output_kind: task.output_kind,
                        quality: &task.quality,
                        format_ext: effective_ext,
                        save_subtitles: task.save_subtitles,
                        limit_rate: limit_str.as_deref(),
                        socket_timeout_secs: cfg.advanced.read_timeout_secs.max(10),
                        extra_args: &cfg.advanced.extra_ytdlp_flags,
                    };
                    let ytdlp_opts = build_ytdlp_runtime_opts(&cfg);

                    let res = run_ytdlp_download_with_options(
                        &ytdlp_bin,
                        &dl_params,
                        &ytdlp_opts,
                        ctx.cancel_token.clone(),
                        |p| ctx.register_process(p),
                        |pct, dl, tot, speed, eta| {
                            ctx.report_progress(
                                pct,
                                dl as i64,
                                tot.map(|v| v as i64),
                                speed as i64,
                                eta.map(|v| v as i64),
                            );
                        },
                    )
                    .await;
                    ctx.unregister_process();

                    match res {
                        Ok(done) => {
                            let _ = ctx.transition_processing();
                            let temp_out = PathBuf::from(&done.temp_output_path);
                            let expect = VerifyExpectations {
                                want_video: task.output_kind == OutputKind::Video,
                                want_audio: task.output_kind == OutputKind::Audio,
                                expected_duration_secs: None,
                                min_duration_ratio: 0.95,
                            };
                            match verify_completed_output(
                                ffprobe_path.as_deref(),
                                &temp_out,
                                expect,
                            )
                            .await
                            {
                                Ok(actual) => {
                                    if let Some(note) = &actual.verification_note {
                                        ctx.record_warning("verification", note);
                                    }
                                    let playlist_title = self.resolve_playlist_title(&task);
                                    match promote_task_output(
                                        &temp_out,
                                        &save_dir,
                                        &task,
                                        playlist_title.as_deref(),
                                        &tpl,
                                        effective_ext,
                                    ) {
                                        Ok(final_path) => ExecutionOutcome::DownloadVerified {
                                            final_path: final_path.display().to_string(),
                                            total_bytes: actual.size_bytes as i64,
                                        },
                                        Err(e) => ExecutionOutcome::Failed {
                                            code: "move_failed".into(),
                                            message: format!("Could not save file to folder: {e}"),
                                            details: String::new(),
                                            retryable: false,
                                        },
                                    }
                                }
                                Err(e) => {
                                    let _ = fs::remove_file(&temp_out);
                                    ExecutionOutcome::Failed {
                                        code: "verification_failed".into(),
                                        message: e.to_string(),
                                        details: String::new(),
                                        retryable: false,
                                    }
                                }
                            }
                        }
                        Err((code, message, details, retryable)) => {
                            if code == "cancelled" {
                                ExecutionOutcome::Cancelled
                            } else {
                                ExecutionOutcome::Failed {
                                    code,
                                    message: redact_secrets(&message),
                                    details: redact_secrets(&details),
                                    retryable,
                                }
                            }
                        }
                    }
                }
            }
        })
    }
}
