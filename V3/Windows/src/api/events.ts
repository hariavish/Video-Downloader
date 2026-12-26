import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { CoreStatusResponse, TaskRecord, ToolsEventPayload } from "../types/domain";

export type CoreEvent =
  | { event: "task_state_changed"; payload: { task: TaskRecord } }
  | {
      event: "task_progress";
      payload: {
        task_id: string;
        progress: number;
        downloaded_bytes: number;
        total_bytes: number | null;
        speed_bps: number;
        eta_secs: number | null;
      };
    }
  | {
      event: "task_slow_warning";
      payload: { task_id: string; elapsed_secs: number; message: string };
    }
  | { event: "queue_batch_changed"; payload: { reason: string } }
  | {
      event: "playlist_expanded";
      payload: {
        source_task_id: string;
        group_id: string;
        playlist_title: string;
        entries: TaskRecord[];
      };
    }
  | {
      event: "db_recovery_notice";
      payload: {
        status: CoreStatusResponse["recovery_status"];
        startup_summary: CoreStatusResponse["startup_summary"];
      };
    }
  | {
      event: "queue_finished";
      payload: {
        completed_count: number;
        failed_count: number;
        shutdown_when_done: boolean;
      };
    };

export interface AutoExitCountdownPayload {
  epoch: number;
  seconds: number;
  completed_count: number;
  failed_count: number;
}

export function subscribeCoreEvents(
  handler: (event: CoreEvent) => void,
): Promise<UnlistenFn> {
  return listen<CoreEvent>("grabber://core-event", (ev) => handler(ev.payload));
}

export function subscribeToolsEvents(
  handler: (payload: ToolsEventPayload) => void,
): Promise<UnlistenFn> {
  return listen<ToolsEventPayload>("grabber://tools-event", (ev) =>
    handler(ev.payload),
  );
}

export function subscribeConfirmExit(
  handler: (activeCount: number) => void,
): Promise<UnlistenFn> {
  return listen<number>("grabber://confirm-exit", (ev) => handler(ev.payload));
}

export function subscribeAutoExitCountdown(
  handler: (payload: AutoExitCountdownPayload) => void,
): Promise<UnlistenFn> {
  return listen<AutoExitCountdownPayload>("grabber://auto-exit-countdown", (ev) =>
    handler(ev.payload),
  );
}

export function subscribeAutoExitCancelled(
  handler: () => void,
): Promise<UnlistenFn> {
  return listen("grabber://auto-exit-cancelled", () => handler());
}
