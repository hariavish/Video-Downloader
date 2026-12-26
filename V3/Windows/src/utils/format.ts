import type { LinkMetadata, OutputKind, QualityOptionMeta, TaskRecord, TaskState } from "../types/domain";

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) {
    return "Size unknown";
  }
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 10 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "";
  return `${formatBytes(bps)}/s`;
}

export function formatDuration(secs: number | null | undefined): string {
  if (secs === null || secs === undefined || !Number.isFinite(secs) || secs < 0) {
    return "";
  }
  const s = Math.round(secs);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
  }
  return `${m}:${String(rem).padStart(2, "0")}`;
}

export function formatEta(secs: number | null | undefined): string {
  if (secs === null || secs === undefined || !Number.isFinite(secs) || secs <= 0) {
    return "";
  }
  if (secs < 60) return `${Math.round(secs)}s left`;
  const mins = Math.floor(secs / 60);
  const rem = Math.round(secs % 60);
  if (mins < 60) return `${mins}m ${rem}s left`;
  const hrs = Math.floor(mins / 60);
  return `${hrs}h ${mins % 60}m left`;
}

export function simpleStateLabel(state: TaskState): string {
  switch (state) {
    case "waiting_to_check":
      return "Waiting to check";
    case "checking":
      return "Checking link";
    case "ready":
      return "Ready";
    case "queued":
      return "Waiting";
    case "downloading":
      return "Downloading";
    case "processing":
      return "Preparing file";
    case "completed":
      return "Completed";
    case "paused":
      return "Paused";
    case "retrying":
      return "Retrying";
    case "failed":
      return "Something went wrong";
    case "cancelled":
      return "Cancelled";
    case "removed":
      return "Removed";
  }
}

export function friendlyQualityLabel(quality: string, kind: "video" | "audio", formatExt: string): string {
  if (kind === "audio") {
    return `Audio only · ${(formatExt || "m4a").toUpperCase()}`;
  }
  if (!quality || quality.toLowerCase() === "best") {
    return "Video · Best";
  }
  return `Video · ${quality}`;
}

export function parseInputUrls(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function folderBaseName(dirPath: string): string {
  const norm = dirPath.replace(/[\\/]+$/, "");
  const parts = norm.split(/[\\/]/);
  return parts[parts.length - 1] || dirPath || "Downloads";
}

export function isActiveQueueTask(task: TaskRecord): boolean {
  return (
    task.state === "queued" ||
    task.state === "downloading" ||
    task.state === "processing" ||
    task.state === "retrying" ||
    task.state === "paused"
  );
}

export function dateGroupLabel(timestampMs: number): "Today" | "Yesterday" | "Earlier" {
  const now = new Date();
  const startToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startYesterday = startToday - 86_400_000;
  if (timestampMs >= startToday) return "Today";
  if (timestampMs >= startYesterday) return "Yesterday";
  return "Earlier";
}

export function heightToHumanLabel(height: number): string {
  if (height >= 4320) return "4320p (8K)";
  if (height >= 2160) return "2160p (4K)";
  if (height >= 1440) return "1440p (2K)";
  if (height === 1080) return "1080p (Full HD)";
  if (height === 720) return "720p (HD)";
  return `${height}p`;
}

export function parsePreferredHeight(quality: string): number | null {
  const s = quality.trim().toLowerCase();
  if (!s || s === "best" || s === "best available" || s === "max" || s === "source") {
    return null;
  }
  if (s === "8k" || s === "4320p" || s === "4320") return 4320;
  if (s === "4k" || s === "2160p" || s === "2160" || s === "uhd") return 2160;
  if (s === "2k" || s === "1440p" || s === "1440" || s === "qhd") return 1440;
  const match = s.match(/^(\d{3,4})/);
  if (!match) return null;
  const num = Number.parseInt(match[1], 10);
  return num >= 144 ? num : null;
}

export interface ResolvedPrepChoice {
  maxAvailableHeight: number | null;
  maxAvailableLabel: string | null;
  selectedOption: QualityOptionMeta | null;
  resolvedQualityId: string;
  resolvedQualityLabel: string;
  fallbackWarning: string | null;
  unavailableError: string | null;
  estimatedBytes: number | null;
}

export function resolvePreferredQualityForMeta(
  preferredQuality: string,
  meta: LinkMetadata | null,
  outputKind: OutputKind,
  formatExt: string,
  allowFallback = true,
): ResolvedPrepChoice {
  const extKey = formatExt.toLowerCase();
  const options = meta?.quality_options.filter((q) => q.output_kind === outputKind) ?? [];

  if (outputKind === "audio") {
    const audioOpt = options[0] ?? null;
    const est = audioOpt?.estimates_by_ext?.[extKey] ?? audioOpt?.estimate_bytes ?? null;
    return {
      maxAvailableHeight: null,
      maxAvailableLabel: null,
      selectedOption: audioOpt,
      resolvedQualityId: "best",
      resolvedQualityLabel: `Audio · ${formatExt.toUpperCase()}`,
      fallbackWarning: null,
      unavailableError: null,
      estimatedBytes: est,
    };
  }

  const heights = [...(meta?.available_heights ?? [])].sort((a, b) => b - a);
  const maxH = heights[0] ?? null;
  const maxAvailableLabel = maxH !== null ? heightToHumanLabel(maxH) : null;

  if (heights.length === 0) {
    const bestOpt = options[0] ?? null;
    const est = bestOpt?.estimates_by_ext?.[extKey] ?? bestOpt?.estimate_bytes ?? null;
    return {
      maxAvailableHeight: null,
      maxAvailableLabel: null,
      selectedOption: bestOpt,
      resolvedQualityId: preferredQuality || "best",
      resolvedQualityLabel:
        preferredQuality === "best"
          ? "Best available"
          : `${preferredQuality} (pending source check)`,
      fallbackWarning: null,
      unavailableError: null,
      estimatedBytes: est,
    };
  }

  const prefH = parsePreferredHeight(preferredQuality);
  if (prefH === null) {
    const targetId = `${maxH}p`;
    const opt =
      options.find((o) => o.id === targetId) ??
      options.find((o) => o.id === "best") ??
      options[0] ??
      null;
    const est = opt?.estimates_by_ext?.[extKey] ?? opt?.estimate_bytes ?? null;
    return {
      maxAvailableHeight: maxH,
      maxAvailableLabel,
      selectedOption: opt,
      resolvedQualityId: targetId,
      resolvedQualityLabel: heightToHumanLabel(maxH),
      fallbackWarning: null,
      unavailableError: null,
      estimatedBytes: est,
    };
  }

  if (heights.includes(prefH)) {
    const targetId = `${prefH}p`;
    const opt = options.find((o) => o.id === targetId) ?? options[0] ?? null;
    const est = opt?.estimates_by_ext?.[extKey] ?? opt?.estimate_bytes ?? null;
    return {
      maxAvailableHeight: maxH,
      maxAvailableLabel,
      selectedOption: opt,
      resolvedQualityId: targetId,
      resolvedQualityLabel: heightToHumanLabel(prefH),
      fallbackWarning: null,
      unavailableError: null,
      estimatedBytes: est,
    };
  }

  if (!allowFallback) {
    return {
      maxAvailableHeight: maxH,
      maxAvailableLabel,
      selectedOption: null,
      resolvedQualityId: preferredQuality,
      resolvedQualityLabel: `${heightToHumanLabel(prefH)} (unavailable)`,
      fallbackWarning: null,
      unavailableError: `${heightToHumanLabel(prefH)} is not available (highest: ${maxAvailableLabel ?? "unknown"}).`,
      estimatedBytes: null,
    };
  }

  const fallbackH = heights.find((h) => h <= prefH);
  if (fallbackH !== undefined) {
    const targetId = `${fallbackH}p`;
    const opt = options.find((o) => o.id === targetId) ?? options[0] ?? null;
    const est = opt?.estimates_by_ext?.[extKey] ?? opt?.estimate_bytes ?? null;
    return {
      maxAvailableHeight: maxH,
      maxAvailableLabel,
      selectedOption: opt,
      resolvedQualityId: targetId,
      resolvedQualityLabel: heightToHumanLabel(fallbackH),
      fallbackWarning: `${heightToHumanLabel(prefH)} unavailable — using ${heightToHumanLabel(fallbackH)}`,
      unavailableError: null,
      estimatedBytes: est,
    };
  }

  const lowestH = heights[heights.length - 1];
  return {
    maxAvailableHeight: maxH,
    maxAvailableLabel,
    selectedOption: null,
    resolvedQualityId: preferredQuality,
    resolvedQualityLabel: `${heightToHumanLabel(prefH)} (unavailable)`,
    fallbackWarning: null,
    unavailableError: `No resolution at or below ${heightToHumanLabel(prefH)} is available (lowest: ${heightToHumanLabel(lowestH)}).`,
    estimatedBytes: null,
  };
}
