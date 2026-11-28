import type { HistoryEntry } from "./types";

export type LastDownloadState = "known" | "never" | "unavailable";

export function lastDownloadState(
  entry: Pick<HistoryEntry, "downloads" | "lastDownload">,
): LastDownloadState {
  if (entry.lastDownload) return "known";
  return (entry.downloads ?? 0) > 0 ? "unavailable" : "never";
}
