import type { DownloadEvent, FileRequestUploadEvent, HistoryEntry } from "./types";

/** Produces a portable default name for the native save dialog. */
export function suggestedFileName(name: string, fallback: string): string {
  const cleaned = name
    .trim()
    .replace(/[\\/:*?"<>|\u0000-\u001f]/g, "-")
    .replace(/[. ]+$/, "");
  return cleaned || fallback;
}

/**
 * Returns the first download of each file that was still unknown to the user
 * (zero downloads) and has not been notified already in this session.
 */
export function firstDownloadAlerts(
  history: HistoryEntry[],
  eligible: Map<string, boolean>,
  events: DownloadEvent[],
  notified: Set<string>,
): DownloadEvent[] {
  const known = new Map(history.map((entry) => [entry.id, entry]));
  const ordered = [...events].sort((left, right) => left.downloadedAt - right.downloadedAt);
  const alerts: DownloadEvent[] = [];
  for (const event of ordered) {
    if (eligible.get(event.id) !== true || notified.has(event.id)) continue;
    notified.add(event.id);
    alerts.push({
      ...event,
      name: event.name.trim() || known.get(event.id)?.name || event.name,
    });
  }
  return alerts;
}

/**
 * Returns each file received through a file request once, in upload order.
 * The notification is sent for every new file, not only for the first one.
 */
export function fileRequestUploadAlerts(
  events: FileRequestUploadEvent[],
  notified: Set<string>,
): FileRequestUploadEvent[] {
  const alerts: FileRequestUploadEvent[] = [];
  for (const event of [...events].sort((left, right) => left.uploadedAt - right.uploadedAt)) {
    if (notified.has(event.id)) continue;
    notified.add(event.id);
    alerts.push(event);
  }
  return alerts;
}
