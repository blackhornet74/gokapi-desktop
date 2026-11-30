import type { DownloadEvent, HistoryEntry } from "./types";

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
