import type { HistoryEntry } from "./types";
import { sameServerUrl } from "./url";

export type LastDownloadState = "known" | "never" | "unavailable";

export function lastDownloadState(
  entry: Pick<HistoryEntry, "downloads" | "lastDownload">,
): LastDownloadState {
  if (entry.lastDownload) return "known";
  return (entry.downloads ?? 0) > 0 ? "unavailable" : "never";
}

export function currentHistory(
  entries: HistoryEntry[],
  serverUrl: string,
  connectionRevision: string | null,
): HistoryEntry[] {
  if (!connectionRevision) return [];
  return entries.filter(
    (entry) =>
      entry.connectionRevision === connectionRevision &&
      entry.serverUrl !== undefined &&
      sameServerUrl(entry.serverUrl, serverUrl),
  );
}
