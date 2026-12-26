import { invoke } from "@tauri-apps/api/core";
import type {
  AdvancedSettings,
  AuthStatusInfo,
  CleanupPreview,
  ConversionPreset,
  ConversionResult,
  CoreStatusResponse,
  DiskSpaceInfo,
  DuplicateMatchMode,
  ExistingUrlMatch,
  LogEntry,
  NetworkTestResult,
  OutputKind,
  PlaylistGroupRecord,
  RecentlyRemovedItem,
  RemovedBatchSummary,
  SettingsExportBundle,
  SimpleSettings,
  StartReadyItem,
  TaskRecord,
  ToolVersionsInfo,
  ToolsEventPayload,
  ToolsStatus,
  V2ImportPreview,
  V2ImportRequest,
  V2ImportResult,
} from "../types/domain";

export interface SubmitLinksRequest {
  urls: string[];
  output_kind?: OutputKind;
  quality?: string;
  format_ext?: string;
  save_dir?: string;
  save_subtitles?: boolean;
  auto_start?: boolean;
}

export const api = {
  getCoreStatus: () => invoke<CoreStatusResponse>("get_core_status"),
  listTasks: (includeRemoved = false) =>
    invoke<TaskRecord[]>("list_tasks", { includeRemoved }),
  getPlaylistGroups: () => invoke<PlaylistGroupRecord[]>("get_playlist_groups"),
  submitLinks: (req: SubmitLinksRequest) =>
    invoke<TaskRecord[]>("submit_links", { req }),
  startReadyTasks: (items: StartReadyItem[]) =>
    invoke<TaskRecord[]>("start_ready_tasks", { items }),
  pauseTask: (taskId: string) => invoke<TaskRecord>("pause_task", { taskId }),
  pauseAllTasks: () => invoke<TaskRecord[]>("pause_all_tasks"),
  resumeTask: (taskId: string) => invoke<TaskRecord>("resume_task", { taskId }),
  resumeAllTasks: () => invoke<TaskRecord[]>("resume_all_tasks"),
  cancelTask: (taskId: string) => invoke<TaskRecord>("cancel_task", { taskId }),
  retryTask: (taskId: string) => invoke<TaskRecord>("retry_task", { taskId }),
  removeTasksBatch: (
    kind: string,
    description: string,
    taskIds: string[],
    expectedStates?: Record<string, string>,
  ) =>
    invoke<[string, TaskRecord[]]>("remove_tasks_batch", {
      kind,
      description,
      taskIds,
      expectedStates,
    }),
  removeInterruptedTasks: () =>
    invoke<[string, TaskRecord[]]>("remove_interrupted_tasks"),
  getSettings: () => invoke<SimpleSettings>("get_settings"),
  saveSettings: (settings: SimpleSettings) =>
    invoke<SimpleSettings>("save_settings", { settings }),
  getDiskSpace: (path?: string) =>
    invoke<DiskSpaceInfo>("get_disk_space_info", { path }),
  readClipboardLink: () => invoke<string | null>("read_clipboard_link"),
  readClipboardLinks: () => invoke<string[]>("read_clipboard_links"),
  extractUrlsFromDrop: (text: string) =>
    invoke<string[]>("extract_urls_from_drop", { text }),
  openTaskFile: (taskId: string) => invoke<void>("open_task_file", { taskId }),
  showTaskInFolder: (taskId: string) =>
    invoke<void>("show_task_in_folder", { taskId }),
  downloadAgain: (taskId: string) =>
    invoke<TaskRecord>("download_again", { taskId }),
  clearHistory: () => invoke<number>("clear_history"),
  refreshHistoryFiles: () => invoke<TaskRecord[]>("refresh_history_files"),
  locateMissingFile: (taskId: string, newPath: string) =>
    invoke<TaskRecord>("locate_missing_file", { taskId, newPath }),
  getToolsStatus: () => invoke<ToolsEventPayload>("get_tools_status"),
  installOrRepairTools: () => invoke<ToolsStatus>("install_or_repair_tools"),
  checkDbIntegrity: () => invoke<boolean>("check_db_integrity"),
  createDbBackup: () => invoke<string>("create_db_backup"),
  previewKeepFirstOnly: () => invoke<CleanupPreview>("preview_keep_first_only"),
  previewRemoveDuplicates: (mode?: DuplicateMatchMode) =>
    invoke<CleanupPreview>("preview_remove_duplicates", { mode }),
  checkExistingUrlDuplicates: (urls: string[], outputKind?: OutputKind) =>
    invoke<ExistingUrlMatch[]>("check_existing_url_duplicates", {
      urls,
      outputKind,
    }),
  getLatestUndoableBatch: () =>
    invoke<RemovedBatchSummary | null>("get_latest_undoable_batch"),
  undoRemovedBatch: (batchId: string) =>
    invoke<TaskRecord[]>("undo_removed_batch", { batchId }),
  listRecentlyRemoved: () =>
    invoke<RecentlyRemovedItem[]>("list_recently_removed"),
  restoreRemovedTasks: (taskIds: string[]) =>
    invoke<TaskRecord[]>("restore_removed_tasks", { taskIds }),
  discardRemovedTasksPermanently: (taskIds: string[]) =>
    invoke<number>("discard_removed_tasks_permanently", { taskIds }),
  reorderQueueTasks: (orderedIds: string[]) =>
    invoke<void>("reorder_queue_tasks", { orderedIds }),
  moveTasksToEdge: (taskIds: string[], toTop: boolean) =>
    invoke<void>("move_tasks_to_edge", { taskIds, toTop }),
  setTasksPriority: (taskIds: string[], priority: number) =>
    invoke<number>("set_tasks_priority", { taskIds, priority }),
  setTasksSchedule: (taskIds: string[], scheduledStartAt: number | null) =>
    invoke<number>("set_tasks_schedule", { taskIds, scheduledStartAt }),
  hideCompletedFromQueue: (taskIds?: string[]) =>
    invoke<number>("hide_completed_from_queue", { taskIds }),
  bulkPauseTasks: (taskIds: string[]) =>
    invoke<TaskRecord[]>("bulk_pause_tasks", { taskIds }),
  bulkResumeTasks: (taskIds: string[]) =>
    invoke<TaskRecord[]>("bulk_resume_tasks", { taskIds }),
  bulkCancelTasks: (taskIds: string[]) =>
    invoke<TaskRecord[]>("bulk_cancel_tasks", { taskIds }),
  bulkRetryTasks: (taskIds: string[]) =>
    invoke<TaskRecord[]>("bulk_retry_tasks", { taskIds }),
  getAdvancedSettings: () =>
    invoke<AdvancedSettings>("get_advanced_settings"),
  saveAdvancedSettings: (settings: AdvancedSettings) =>
    invoke<AdvancedSettings>("save_advanced_settings_cmd", { settings }),
  resetAdvancedSettings: () =>
    invoke<AdvancedSettings>("reset_advanced_settings"),
  getAuthStatus: () => invoke<AuthStatusInfo>("get_auth_status"),
  importCookieFile: (sourcePath: string) =>
    invoke<AuthStatusInfo>("import_cookie_file", { sourcePath }),
  clearAuthConfig: () => invoke<AuthStatusInfo>("clear_auth_config"),
  saveProxyCredentials: (username: string, password: string) =>
    invoke<AuthStatusInfo>("save_proxy_credentials_cmd", { username, password }),
  clearProxyCredentials: () =>
    invoke<AuthStatusInfo>("clear_proxy_credentials_cmd"),
  testNetworkConnection: (targetUrl?: string) =>
    invoke<NetworkTestResult>("test_network_connection", { targetUrl }),
  getToolVersions: () => invoke<ToolVersionsInfo>("get_tool_versions"),
  updateYtdlp: () => invoke<ToolsStatus>("update_ytdlp"),
  rollbackYtdlp: () => invoke<ToolsStatus>("rollback_ytdlp"),
  getDiagnosticLogs: (limit?: number) =>
    invoke<LogEntry[]>("get_diagnostic_logs", { limit }),
  exportDiagnosticsBundle: (destPath: string) =>
    invoke<string>("export_diagnostics_bundle", { destPath }),
  exportSettingsBundle: (destPath: string) =>
    invoke<string>("export_settings_bundle", { destPath }),
  importSettingsBundle: (sourcePath: string) =>
    invoke<SettingsExportBundle>("import_settings_bundle", { sourcePath }),
  restoreDbFromBackup: (backupPath: string) =>
    invoke<string>("restore_db_from_backup", { backupPath }),
  runMediaConversion: (
    sourcePath: string,
    preset: ConversionPreset,
    destDir?: string,
  ) =>
    invoke<ConversionResult>("run_media_conversion", {
      sourcePath,
      destDir,
      preset,
    }),
  hideToTray: () => invoke<void>("hide_to_tray"),
  showMainWindow: () => invoke<void>("show_main_window"),
  quitAppCleanly: () => invoke<void>("quit_app_cleanly"),
  cancelAutoShutdown: () => invoke<void>("cancel_auto_shutdown"),
  confirmAutoExitNow: () => invoke<void>("confirm_auto_exit_now"),
  pauseAndQuit: () => invoke<void>("pause_and_quit"),
  previewV2Import: (v2Dir?: string) =>
    invoke<V2ImportPreview>("preview_v2_import_cmd", { v2Dir }),
  executeV2Import: (req: V2ImportRequest) =>
    invoke<V2ImportResult>("execute_v2_import_cmd", { req }),
};
