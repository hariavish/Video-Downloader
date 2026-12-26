export type TaskState =
  | "waiting_to_check"
  | "checking"
  | "ready"
  | "queued"
  | "downloading"
  | "processing"
  | "completed"
  | "paused"
  | "retrying"
  | "failed"
  | "cancelled"
  | "removed";

export type OutputKind = "video" | "audio";
export type EngineKind = "ytdlp" | "hls" | "direct";

export interface PlaylistEntryMeta {
  index: number;
  id: string;
  url: string;
  title: string;
  duration_secs: number | null;
  uploader: string | null;
  thumbnail_url: string | null;
  unavailable: boolean;
}

export interface QualityOptionMeta {
  id: string;
  label: string;
  height: number | null;
  output_kind: OutputKind;
  estimate_bytes: number | null;
  format_ext: string;
  estimates_by_ext?: Record<string, number>;
}

export interface FormatDetailMeta {
  format_id: string;
  ext: string;
  resolution: string;
  height: number | null;
  fps: number | null;
  vcodec: string;
  acodec: string;
  hdr: string | null;
  tbr_kbps: number | null;
  filesize_bytes: number | null;
}

export interface LinkMetadata {
  is_playlist: boolean;
  playlist_title: string | null;
  is_combined_video_playlist: boolean;
  entries: PlaylistEntryMeta[];
  quality_options: QualityOptionMeta[];
  available_heights?: number[];
  unavailable_qualities?: string[];
  detailed_formats?: FormatDetailMeta[];
  subtitles_available: boolean;
  platform: string;
  canonical_video_id: string;
  playlist_id: string;
}

export interface TaskRecord {
  id: string;
  url: string;
  canonical_url: string;
  media_key: string;
  output_kind: OutputKind;
  engine: EngineKind;
  state: TaskState;
  prior_state: TaskState | null;
  title: string;
  uploader: string | null;
  thumbnail_url: string | null;
  duration_secs: number | null;
  quality: string;
  format_ext: string;
  save_dir: string;
  temp_dir: string;
  final_path: string | null;
  file_missing: boolean;
  playlist_group_id: string | null;
  playlist_index: number | null;
  queue_order: number;
  progress: number;
  downloaded_bytes: number;
  total_bytes: number | null;
  speed_bps: number;
  eta_secs: number | null;
  attempt_count: number;
  max_retries: number;
  error_code: string | null;
  error_message: string | null;
  error_details: string | null;
  is_retryable: boolean;
  removed_batch_id: string | null;
  created_at: number;
  updated_at: number;
  started_at: number | null;
  completed_at: number | null;
  metadata_json: string | null;
  save_subtitles: boolean;
  priority: number;
  scheduled_start_at: number | null;
  hidden_from_queue: boolean;
}

export interface SimpleSettings {
  default_save_dir: string;
  default_output_kind: OutputKind;
  default_quality: string;
  ask_quality_each_time: boolean;
  offer_clipboard_links: boolean;
  notify_on_complete: boolean;
  notify_on_failure?: boolean;
  notify_on_queue_complete?: boolean;
  close_behavior: "tray" | "exit";
  minimize_to_tray?: boolean;
  start_minimized_to_tray?: boolean;
  launch_at_startup?: boolean;
  confirm_before_exit?: boolean;
  auto_start_downloads?: boolean;
  preserve_playlist_order?: boolean;
  theme: "system" | "light" | "dark";
  accent_color: "blue" | "teal" | "plum" | "graphite";
  list_density: "comfortable" | "compact";
  reduce_motion: "system" | "on" | "off";
  high_contrast?: boolean;
  font_scale?: "normal" | "large";
  ui_mode: "simple" | "advanced";
}

export interface AdvancedSettings {
  proxy_enabled: boolean;
  proxy_scheme: "http" | "https" | "socks4" | "socks5";
  proxy_host: string;
  proxy_port: number;
  connect_timeout_secs: number;
  read_timeout_secs: number;
  speed_limit_kbps: number;
  max_concurrent_downloads: number;
  max_concurrent_checks: number;
  max_retries: number;
  retry_delay_secs: number;
  auth_mode: "none" | "browser" | "cookie_file";
  browser_name:
    | "safari"
    | "chrome"
    | "edge"
    | "firefox"
    | "brave"
    | "opera"
    | "vivaldi"
    | "chromium";
  custom_format_expr: string;
  embed_metadata: boolean;
  embed_thumbnail: boolean;
  embed_chapters: boolean;
  fragment_concurrency: number;
  extra_ytdlp_flags: string[];
  preferred_merge_container: "auto" | "mp4" | "mkv" | "webm";
  audio_bitrate_kbps: number;
  output_template: string;
  duplicate_match_mode: DuplicateMatchMode;
  schedule_window_enabled: boolean;
  schedule_start_hhmm: string;
  schedule_end_hhmm: string;
  schedule_days: number[];
  pause_outside_window: boolean;
  shutdown_when_done: boolean;
  log_retention_days: number;
}

export interface AuthStatusInfo {
  auth_mode: string;
  browser_name: string;
  cookie_file_present: boolean;
  cookie_entry_count: number;
  has_proxy_credentials: boolean;
  proxy_username: string | null;
}

export interface NetworkTestResult {
  status_code: number;
  latency_ms: number;
  summary: string;
}

export interface ToolVersionsInfo {
  ytdlp_version: string | null;
  ffmpeg_version: string | null;
  ffprobe_version: string | null;
}

export interface LogEntry {
  timestamp_ms: number;
  level: string;
  category: string;
  task_id: string | null;
  message: string;
}

export type ConversionPreset =
  | "video_to_mp3"
  | "video_to_m4a"
  | "audio_to_mp3"
  | "audio_to_m4a"
  | "audio_to_flac"
  | "audio_to_opus"
  | "audio_to_wav"
  | "remux_mp4"
  | "remux_mkv"
  | "scale_1080p"
  | "scale_720p"
  | "extract_thumbnail"
  | "extract_subtitles";

export interface ConversionResult {
  source_path: string;
  output_path: string;
  preset: ConversionPreset;
  size_bytes: number;
}

export interface SettingsExportBundle {
  simple: SimpleSettings;
  advanced: AdvancedSettings;
}

export interface V2ImportPreview {
  v2_dir: string;
  v2_dir_found: boolean;
  settings_found: boolean;
  detected_save_dir: string | null;
  history_importable_count: number;
  queue_importable_count: number;
  skipped_duplicates_count: number;
  skipped_invalid_count: number;
  sample_titles: string[];
  security_note: string;
}

export interface V2ImportRequest {
  v2_dir?: string;
  import_settings: boolean;
  import_history: boolean;
  import_queue: boolean;
}

export interface V2ImportResult {
  settings_imported: boolean;
  history_imported: number;
  queue_imported: number;
  skipped_duplicates: number;
  skipped_invalid: number;
  backup_path: string;
}

export interface ToolsStatus {
  tools_dir: string;
  ytdlp_path: string;
  ytdlp_present: boolean;
  can_rollback_ytdlp: boolean;
  ffmpeg_path: string;
  ffmpeg_present: boolean;
  ffprobe_path: string;
  ffprobe_present: boolean;
  ffmpeg_pin_id: string | null;
}

export interface ToolsEventPayload {
  installing: boolean;
  status: ToolsStatus;
  error: string | null;
}

export interface DiskSpaceInfo {
  supported: boolean;
  free_bytes: number;
  total_bytes: number;
}

export type DbRecoveryStatus =
  | { kind: "healthy" }
  | { kind: "restored_from_backup"; corrupt_archive: string; backup_used: string }
  | { kind: "quarantined_no_backup"; corrupt_archive: string };

export interface StartupRecoverySummary {
  interrupted_downloads: number;
  reset_checks: number;
}

export interface PlaylistGroupRecord {
  id: string;
  source_url: string;
  title: string;
  created_at: number;
}

export interface CoreStatusResponse {
  app_version: string;
  db_path: string;
  recovery_status: DbRecoveryStatus;
  startup_summary: StartupRecoverySummary;
  task_count: number;
}

export interface StartReadyItem {
  task_id: string;
  output_kind: OutputKind;
  quality: string;
  format_ext: string;
  save_dir?: string;
  save_subtitles: boolean;
  single_video_only?: boolean;
  allow_fallback?: boolean;
}

export function parseLinkMetadata(raw: string | null): LinkMetadata | null {
  if (!raw) return null;
  try {
    return JSON.parse(raw) as LinkMetadata;
  } catch {
    return null;
  }
}

export type CleanupKind = "keep_first_only" | "remove_duplicates";
export type CleanupAction = "keep" | "remove";
export type DuplicateMatchMode =
  | "format_and_output_kind"
  | "format_quality_and_kind"
  | "output_kind_only";

export interface CleanupPreviewItem {
  task_id: string;
  title: string;
  state: TaskState;
  playlist_group_id: string | null;
  playlist_title: string | null;
  playlist_index: number | null;
  output_kind: OutputKind;
  format_ext: string;
  quality: string;
  action: CleanupAction;
  default_checked_for_removal: boolean;
  locked_keep: boolean;
  is_active_or_paused: boolean;
  reason: string;
  duplicate_group_key: string | null;
  retained_task_id: string | null;
  retained_title: string | null;
}

export interface CleanupPreview {
  kind: CleanupKind;
  total_groups: number;
  keep_count: number;
  remove_count: number;
  untouched_individual_count: number;
  warnings: string[];
  items: CleanupPreviewItem[];
}

export interface ExistingUrlMatch {
  url: string;
  existing_task_id: string;
  existing_title: string;
  existing_state: TaskState;
  output_kind: OutputKind;
  format_ext: string;
}

export interface RemovedBatchSummary {
  id: string;
  kind: string;
  description: string;
  created_at: number;
  expires_at: number;
  item_count: number;
}

export interface RecentlyRemovedItem {
  task: TaskRecord;
  batch_kind: string;
  batch_description: string;
  removed_at: number;
  expires_at: number;
  playlist_title: string | null;
}
