import type { Bootstrap, ConnectionIdentity, HistoryEntry } from "./types";

export type LastDownloadState = "known" | "never" | "unavailable";

export function lastDownloadState(
  entry: Pick<HistoryEntry, "downloads" | "lastDownload">,
): LastDownloadState {
  if (entry.lastDownload) return "known";
  return (entry.downloads ?? 0) > 0 ? "unavailable" : "never";
}

export function currentHistory(
  entries: HistoryEntry[],
  identity: ConnectionIdentity | null,
): HistoryEntry[] {
  return identity ? entries.filter((entry) => sameIdentity(entry, identity)) : [];
}

export function connectionIdentity(view: Bootstrap | null): ConnectionIdentity | null {
  const revision = view?.connectionRevision;
  return revision && view.keyPresent
    ? { serverUrl: view.settings.serverUrl, connectionRevision: revision }
    : null;
}

export function sameIdentity(
  left: ConnectionIdentity | null,
  right: ConnectionIdentity | null,
): boolean {
  if (!left || !right) return left === right;
  return left.serverUrl === right.serverUrl && left.connectionRevision === right.connectionRevision;
}
