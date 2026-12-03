export interface PendingReleaseNotes {
  version: string;
  notes: string;
}

const STORAGE_KEY = "gokapi.pendingReleaseNotes";

export function savePendingReleaseNotes(release: PendingReleaseNotes): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(release));
  } catch {
    // A blocked storage backend only loses the post-update notes.
  }
}

/**
 * Returns the notes saved before the update only when they belong to the
 * version now running, and always clears them.
 */
export function takePendingReleaseNotes(version: string): PendingReleaseNotes | null {
  let raw: string | null;
  try {
    raw = window.localStorage.getItem(STORAGE_KEY);
    if (raw === null) return null;
    window.localStorage.removeItem(STORAGE_KEY);
  } catch {
    return null;
  }
  try {
    const parsed = JSON.parse(raw) as Partial<PendingReleaseNotes> | null;
    if (parsed?.version !== version || typeof parsed.notes !== "string" || !parsed.notes.trim()) {
      return null;
    }
    return { version: parsed.version, notes: parsed.notes };
  } catch {
    return null;
  }
}
