export type Language = "en" | "it";

export interface Settings {
  serverUrl: string;
  days: number;
  downloads: number;
  language: Language;
  refreshSeconds: number;
}

export interface ConnectionIdentity {
  serverUrl: string;
  connectionRevision: string;
}

export interface HistoryEntry extends ConnectionIdentity {
  id: string;
  name: string;
  url: string;
  time: string;
  downloads?: number;
  lastDownload?: string | null;
  expiresAt?: string | null;
}

export interface FileRequestFile {
  id: string;
  name: string;
  sizeBytes: number;
  uploadDate: number;
}

export interface FileRequest {
  id: string;
  name: string;
  notes: string;
  expiry: number;
  maxFiles: number;
  maxSize: number;
  uploadedFiles: number;
  totalFileSize: number;
  creationDate: number;
  lastUpload: number;
  publicUrl: string | null;
  files: FileRequestFile[];
}

export interface FileRequestList {
  requests: FileRequest[];
  filesAvailable: boolean;
}

export interface FileRequestDraft {
  id?: string | null;
  name: string;
  notes: string;
  expiry: number;
  maxFiles: number;
  maxSize: number;
}

export interface DownloadEvent {
  id: string;
  name: string;
  ip: string | null;
  downloadedAt: number;
}

export interface FileRequestUploadEvent {
  id: string;
  name: string;
  requestId: string;
  requestName: string;
  uploadedAt: number;
}

export interface DownloadPoll {
  events: DownloadEvent[];
  fileRequestUploads: FileRequestUploadEvent[];
  cursor: number;
}

export interface SyncResult extends DeleteResult {
  logsAvailable: boolean | null;
}

export interface Bootstrap {
  settings: Settings;
  keyPresent: boolean;
  keySource: "keyring" | "file" | null;
  history: HistoryEntry[];
  version: string;
  connectionRevision: string | null;
  connectionSuspended: boolean;
  connectionBlocked: boolean;
  historyDurable: boolean;
  historyRevision: number;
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
  identity: ConnectionIdentity;
  options: UploadOptions;
}

export interface UploadResult extends DeleteResult {
  entry: HistoryEntry | null;
}

export interface DeleteResult {
  history: HistoryEntry[] | null;
  stale: boolean;
  identity: ConnectionIdentity;
  historyDurable: boolean | null;
  historyRevision: number | null;
}

export type DeleteStatus = "deleted" | "alreadyAbsent" | "failed" | "notAttempted";

export interface DeleteEntryResult {
  id: string;
  status: DeleteStatus;
}

export interface BulkDeleteResult extends DeleteResult {
  outcomes: DeleteEntryResult[];
}

export interface ProgressEvent {
  id: string;
  identity: ConnectionIdentity;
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
