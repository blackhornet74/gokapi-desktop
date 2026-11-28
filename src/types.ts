export type Language = "en" | "it";

export interface Settings {
  serverUrl: string;
  days: number;
  downloads: number;
  language: Language;
  refreshSeconds: number;
}

export interface HistoryEntry {
  id: string;
  name: string;
  url: string;
  time: string;
  downloads?: number;
  lastDownload?: string | null;
  expiresAt?: string | null;
  serverUrl?: string;
  connectionRevision?: string;
}

export interface SyncResult {
  history: HistoryEntry[] | null;
  logsAvailable: boolean | null;
  stale: boolean;
  connectionRevision: string;
}

export interface Bootstrap {
  settings: Settings;
  keyPresent: boolean;
  keySource: "keyring" | "file" | null;
  history: HistoryEntry[];
  version: string;
  connectionRevision: string | null;
  connectionSuspended: boolean;
}

export interface ServerInfo {
  maxFileSizeMb: number;
  maxChunkSizeMb: number;
  e2e: boolean;
}

export interface UploadOptions {
  days: number;
  downloads: number;
  password: string;
}

export interface UploadJob {
  id: string;
  path: string;
  name: string;
  isFolder: boolean;
  temporary: boolean;
  connectionRevision: string;
  options: UploadOptions;
}

export interface UploadResult {
  entry: HistoryEntry | null;
  stale: boolean;
  connectionRevision: string;
}

export interface DeleteResult {
  history: HistoryEntry[] | null;
  stale: boolean;
  connectionRevision: string;
}

export type DeleteStatus = "deleted" | "alreadyAbsent" | "failed" | "notAttempted";

export interface DeleteEntryResult {
  id: string;
  status: DeleteStatus;
}

export interface BulkDeleteResult {
  history: HistoryEntry[] | null;
  stale: boolean;
  connectionRevision: string;
  outcomes: DeleteEntryResult[];
}

export interface ProgressEvent {
  id: string;
  sent: number;
  total: number;
}

export interface PickedImage {
  path: string;
  name: string;
}

export interface CommandError {
  code: string;
  detail?: string | null;
}

export type UpdateStatus =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "available"; version: string; notes?: string }
  | { kind: "downloading"; version: string }
  | { kind: "ready"; version: string }
  | { kind: "error"; message: string };

export interface SaveConnectionResult {
  connectionChanged: boolean;
  view: Bootstrap;
}
