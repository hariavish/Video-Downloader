export type JobStatus = "queued" | "downloading" | "paused" | "done" | "error";
export type Priority = "high" | "normal" | "low";
export type Recurrence = "once" | "daily" | "weekly";
export type InterfaceStyle = "simple" | "premium" | "compact";

export type ActualMediaInfo = {
  width?: number;
  height?: number;
  resolutionLabel?: string;
  vcodec?: string;
  acodec?: string;
  size?: number;
  duration?: number;
  thumbnailEmbedded?: boolean;
  verifiedAt?: number;
};

export type SizeEstimate = {
  bytes: number | null;
  minBytes: number | null;
  maxBytes: number | null;
  precision: "exact" | "approx" | "bitrate" | "unknown";
  videoCodec?: string;
  audioCodec?: string;
  resolution?: string;
};

export type Job = {
  id: string;
  url: string;
  canonicalUrl?: string;
  videoId?: string;
  platform?: string;
  title: string;
  uploader?: string;
  thumbnail: string | null;
  duration: number | null;
  source: "youtube" | "spotify" | "web";
  /** Which download engine runs this job. Missing = the yt-dlp engine (all Version 1/2 jobs). */
  engine?: "ytdlp" | "hls" | "direct";
  streamHeaders?: { referer?: string; userAgent?: string };
  /** HLS output container preference: "auto" | "mp4" | "mkv" */
  container?: string;
  /** Configured speed limit for this job, shown separately from the actual speed. */
  rateLimit?: string;
  vformat: string;
  aformat: string;
  quality: string;
  abitrate: string;
  dir: string;
  folder: string;
  queueId: string;
  priority: Priority;
  order: number;
  status: JobStatus;
  progress: number;
  speed: string;
  speedBytes: number;
  downloadedBytes: number;
  totalBytes: number;
  estimatedBytes: number | null;
  eta: string;
  error: string;
  errorDetails?: string;
  auto: boolean;
  file: string;
  fileMissing?: boolean;
  thumbnailStatus?: "embedded" | "sidecar" | "none" | "failed";
  thumbnailSidecar?: string;
  actual?: ActualMediaInfo;
  retryCount: number;
  createdAt: number;
  startedAt?: number;
  completedAt?: number;
  playlistTitle?: string;
  spotifyMeta?: {
    trackName?: string;
    artists?: string[];
    album?: string;
    trackNumber?: number;
    coverUrl?: string;
    spotifyUrl?: string;
    matchedTitle?: string;
    matchedChannel?: string;
  };
};

export type DownloadQueue = {
  id: string;
  name: string;
  paused: boolean;
  maxParallel: number;
  speedLimit: string; // "" = inherit global
  createdAt: number;
};

export type ScheduleItem = {
  id: string;
  name: string;
  targetType: "url" | "queue";
  url?: string;
  queueId?: string;
  options?: {
    vformat?: string;
    aformat?: string;
    quality?: string;
    abitrate?: string;
    dir?: string;
    folder?: string;
  };
  runAt: string; // ISO string
  recurrence: Recurrence;
  enabled: boolean;
  lastRun?: number;
  nextRun: number;
  lastStatus?: string;
};

export type NotificationItem = {
  id: string;
  type: "done" | "error" | "paused" | "resumed" | "duplicate" | "playlist" | "schedule" | "info";
  title: string;
  message: string;
  timestamp: number;
  read: boolean;
  jobId?: string;
};

export type ChannelSub = {
  url: string;
  name: string;
  seen: string[];
  last: number;
};

export type SettingsState = {
  dir: string;
  speed: string; // "unlimited" | "medium" | "slow" | "custom"
  speedMode: "global" | "per-download";
  speedCustom: string;
  speedMedium: string;
  speedSlow: string;
  checkMinutes: number;
  defaults: {
    vformat: string;
    aformat: string;
    quality: string;
    abitrate: string;
  };
  prefs: Record<string, any>;
  channels: ChannelSub[];
  customPresets: Array<{
    id: string;
    name: string;
    vformat: string;
    aformat: string;
    quality: string;
    abitrate: string;
  }>;
  appearance: Record<string, any>;
};

export type MetadataVideo = {
  id: string;
  title: string;
  uploader?: string;
  source: "youtube" | "spotify" | "web";
  url: string;
  canonicalUrl?: string;
  thumbnail: string | null;
  duration: number | null;
  playlist: string | null;
  heights: number[];
  engine?: "hls" | "direct";
  /** quality labels taken from the stream itself (never invented) */
  qualityOptions?: string[];
  stream?: Record<string, unknown>;
};

export type MetadataResult = {
  url: string;
  isPlaylist?: boolean;
  isCombinedVideoPlaylist?: boolean;
  playlistTitle?: string;
  playlistId?: string;
  playlistThumbnail?: string | null;
  playlistCount?: number;
  uploader?: string;
  videos?: MetadataVideo[];
  error?: string;
  errorHint?: string;
};

export type SpotifyCandidate = {
  id: string;
  title: string;
  channel: string;
  url: string;
  duration: number | null;
  thumbnail: string | null;
  score: number;
};

export type SpotifyTrackMatch = {
  index: number;
  spotifyId: string;
  spotifyUrl: string;
  title: string;
  artists: string[];
  album: string;
  duration: number | null;
  coverUrl: string | null;
  candidates: SpotifyCandidate[];
  selectedCandidate: SpotifyCandidate | null;
  error?: string;
};
