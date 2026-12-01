import { invoke } from "@tauri-apps/api/core";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import { save as tauriSave } from "@tauri-apps/plugin-dialog";
import { sameIdentity } from "./history";
import { sameServerUrl } from "./url";
import type {
  Bootstrap,
  BulkDeleteResult,
  CommandError,
  ConnectionIdentity,
  DeleteResult,
  DownloadPoll,
  FileRequest,
  FileRequestDraft,
  FileRequestList,
  HistoryEntry,
  PickedImage,
  SaveConnectionResult,
  ServerInfo,
  Settings,
  SyncResult,
  UploadJob,
  UploadResult,
} from "./types";

export const isDesktop =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

let mockSettings: Settings = {
  serverUrl: "https://files.example.com/",
  days: 5,
  downloads: 0,
  language: "en",
  refreshSeconds: 60,
};
let mockConnectionRevision = "mock-connection";
let mockKeyPresent = !(
  typeof window !== "undefined" && window.location.search.includes("wizard")
);
let mockHistory: HistoryEntry[] = [];
let mockHistoryRevision = 0;
let mockFileRequests: FileRequest[] = [
  {
    id: "demo-request",
    name: "Team documents",
    notes: "Upload the final revisions here.",
    expiry: 0,
    maxFiles: 20,
    maxSize: 512,
    uploadedFiles: 2,
    totalFileSize: 2_400_000,
    creationDate: Math.floor(Date.now() / 1000) - 86_400,
    lastUpload: Math.floor(Date.now() / 1000) - 3_600,
    publicUrl:
      "https://files.example.com/publicUpload?id=demo-request&key=demo-upload-key",
    files: [
      {
        id: "demo-file-1",
        name: "contract.pdf",
        sizeBytes: 1_400_000,
        uploadDate: Math.floor(Date.now() / 1000) - 3_600,
      },
      {
        id: "demo-file-2",
        name: "notes.txt",
        sizeBytes: 1_000_000,
        uploadDate: Math.floor(Date.now() / 1000) - 7_200,
      },
    ],
  },
];

function mockFileRequestUrl(id: string): string {
  return `https://files.example.com/publicUpload?id=${id}&key=demo-upload-key`;
}

function mockView(): Bootstrap {
  return {
    settings: { ...mockSettings },
    keyPresent: mockKeyPresent,
    keySource: mockKeyPresent ? "keyring" : null,
    history: mockHistory.map((entry) => ({ ...entry })),
    version: "0.1.0",
    connectionRevision: mockKeyPresent ? mockConnectionRevision : null,
    connectionSuspended: false,
    connectionBlocked: false,
    historyDurable: mockKeyPresent,
    historyRevision: mockHistoryRevision,
  };
}

function mockCurrent(identity: ConnectionIdentity | null): boolean {
  return sameIdentity(
    identity,
    mockKeyPresent
      ? { serverUrl: mockSettings.serverUrl, connectionRevision: mockConnectionRevision }
      : null,
  );
}

const wait = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

export function isCommandError(value: unknown): value is CommandError {
  return typeof value === "object" && value !== null && typeof (value as CommandError).code === "string";
}

export function errorCode(value: unknown): string {
  return isCommandError(value) ? value.code : "unknown";
}

export async function copyText(text: string, canCopy: () => boolean): Promise<boolean> {
  if (!canCopy()) return false;
  if (!isDesktop) {
    await navigator.clipboard.writeText(text);
    return true;
  }
  try {
    await tauriWriteText(text);
  } catch {
    // The browser fallback is a new write, admitted only if the original
    // connection still owns the copy intent after the plugin has failed.
    if (!canCopy()) return false;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      throw { code: "clipboard" };
    }
  }
  return true;
}

export async function showMainWindow(): Promise<void> {
  if (isDesktop) return invoke<void>("show_main_window");
}

export async function bootstrap(): Promise<Bootstrap> {
  if (isDesktop) return invoke<Bootstrap>("bootstrap");
  return mockView();
}

export async function saveConnection(
  settings: Settings,
  apiKey: string,
  allowFileFallback: boolean,
  expected: ConnectionIdentity | null,
): Promise<SaveConnectionResult> {
  if (isDesktop) {
    return invoke<SaveConnectionResult>("save_connection", {
      settings,
      apiKey,
      allowFileFallback,
      expected,
    });
  }
  if (!mockCurrent(expected)) {
    throw { code: "stale_connection" };
  }
  const serverChanged = !sameServerUrl(settings.serverUrl, mockSettings.serverUrl);
  if ((!mockKeyPresent || serverChanged) && !apiKey.trim()) {
    throw { code: "key_required" };
  }
  const connectionChanged =
    expected === null ||
    serverChanged ||
    apiKey.trim().length > 0;
  const url = new URL(settings.serverUrl.trim());
  url.pathname = `${url.pathname.replace(/\/+$/, "")}/`;
  mockSettings = { ...settings, serverUrl: url.toString() };
  mockKeyPresent = true;
  if (connectionChanged) {
    mockConnectionRevision = `mock-${crypto.randomUUID()}`;
    mockHistory = [];
    mockHistoryRevision += 1;
  }
  const view = mockView();
  return { connectionChanged, view };
}

export async function verifyServer(serverUrl: string, apiKey: string): Promise<ServerInfo> {
  if (isDesktop) return invoke<ServerInfo>("verify_server", { serverUrl, apiKey });
  await wait(300);
  return { maxFileSizeMb: 2048, maxChunkSizeMb: 45, e2e: false };
}

export async function uploadFile(job: UploadJob): Promise<UploadResult> {
  if (isDesktop) return invoke<UploadResult>("upload_file", { job });
  await wait(700);
  if (!mockCurrent(job.identity)) {
    return {
      entry: null,
      history: null,
      stale: true,
      identity: job.identity,
      historyDurable: null,
      historyRevision: null,
    };
  }
  const entry: HistoryEntry = {
    id: crypto.randomUUID().slice(0, 12),
    name: job.isFolder ? `${job.name}.zip` : job.name,
    url: `https://files.example.com/d?id=${crypto.randomUUID().slice(0, 8)}`,
    time: new Date().toISOString(),
    ...job.identity,
  };
  mockHistory = [entry, ...mockHistory];
  return {
    entry: mockHistory[0],
    history: [...mockHistory],
    stale: false,
    identity: job.identity,
    historyDurable: true,
    historyRevision: ++mockHistoryRevision,
  };
}

export async function cancelUpload(id: string): Promise<void> {
  if (isDesktop) return invoke<void>("cancel_upload", { id });
}

export async function discardTemp(path: string): Promise<void> {
  if (isDesktop) return invoke<void>("discard_temp", { path });
}

export async function deleteRemote(id: string, identity: ConnectionIdentity): Promise<DeleteResult> {
  if (isDesktop) {
    return invoke<DeleteResult>("delete_remote", { id, identity });
  }
  if (!mockCurrent(identity)) {
    return { history: null, stale: true, identity, historyDurable: null, historyRevision: null };
  }
  if (!mockHistory.some((entry) => entry.id === id)) throw { code: "stale_profile" };
  mockHistory = mockHistory.filter((entry) => entry.id !== id);
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    stale: false,
    identity,
    historyDurable: true,
    historyRevision: ++mockHistoryRevision,
  };
}

export async function deleteRemoteMany(
  ids: string[],
  identity: ConnectionIdentity,
): Promise<BulkDeleteResult> {
  if (isDesktop) {
    return invoke<BulkDeleteResult>("delete_remote_many", { ids, identity });
  }
  if (!mockCurrent(identity)) {
    return {
      history: null,
      stale: true,
      identity,
      historyDurable: null,
      historyRevision: null,
      outcomes: ids.map((id) => ({ id, status: "notAttempted" as const })),
    };
  }
  const removed = new Set(ids);
  if (removed.size !== ids.length) throw { code: "unsupported" };
  if (ids.some((id) => !mockHistory.some((entry) => entry.id === id))) throw { code: "stale_profile" };
  mockHistory = mockHistory.filter((entry) => !removed.has(entry.id));
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    stale: false,
    identity,
    historyDurable: true,
    historyRevision: ++mockHistoryRevision,
    outcomes: ids.map((id) => ({ id, status: "deleted" as const })),
  };
}

export async function syncHistory(identity: ConnectionIdentity): Promise<SyncResult> {
  if (isDesktop) return invoke<SyncResult>("sync_history", { identity });
  if (!mockCurrent(identity)) {
    return {
      history: null,
      logsAvailable: null,
      stale: true,
      identity,
      historyDurable: null,
      historyRevision: null,
    };
  }
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    logsAvailable: true,
    stale: false,
    identity,
    historyDurable: true,
    historyRevision: mockHistoryRevision,
  };
}

export async function listFileRequests(identity: ConnectionIdentity): Promise<FileRequestList> {
  if (isDesktop) return invoke<FileRequestList>("list_file_requests", { identity });
  if (!mockCurrent(identity)) throw { code: "stale_connection" };
  await wait(200);
  return {
    requests: mockFileRequests.map((request) => ({
      ...request,
      files: request.files.map((file) => ({ ...file })),
    })),
    filesAvailable: true,
  };
}

export async function saveFileRequest(
  identity: ConnectionIdentity,
  request: FileRequestDraft,
): Promise<FileRequest> {
  if (isDesktop) return invoke<FileRequest>("save_file_request", { identity, request });
  if (!mockCurrent(identity)) throw { code: "stale_connection" };
  await wait(300);
  const existing = request.id
    ? mockFileRequests.find((candidate) => candidate.id === request.id)
    : undefined;
  const id = existing?.id ?? crypto.randomUUID().slice(0, 15);
  const saved: FileRequest = {
    id,
    name: request.name.trim() || "Unnamed request",
    notes: request.notes,
    expiry: request.expiry,
    maxFiles: request.maxFiles,
    maxSize: request.maxSize,
    uploadedFiles: existing?.uploadedFiles ?? 0,
    totalFileSize: existing?.totalFileSize ?? 0,
    creationDate: existing?.creationDate ?? Math.floor(Date.now() / 1000),
    lastUpload: existing?.lastUpload ?? 0,
    publicUrl: mockFileRequestUrl(id),
    files: existing?.files ?? [],
  };
  mockFileRequests = [
    saved,
    ...mockFileRequests.filter((candidate) => candidate.id !== id),
  ];
  return { ...saved };
}

export async function deleteFileRequest(
  identity: ConnectionIdentity,
  id: string,
): Promise<void> {
  if (isDesktop) return invoke<void>("delete_file_request", { identity, id });
  if (!mockCurrent(identity)) throw { code: "stale_connection" };
  await wait(200);
  mockFileRequests = mockFileRequests.filter((request) => request.id !== id);
}

export async function openPublicUrl(url: string): Promise<void> {
  if (isDesktop) return invoke<void>("open_public_url", { url });
  window.open(url, "_blank", "noopener");
}

export async function chooseDownloadPath(
  defaultName: string,
  title: string,
): Promise<string | null> {
  if (isDesktop) return tauriSave({ defaultPath: defaultName, title });
  return `/tmp/${defaultName}`;
}

export async function downloadRemote(
  identity: ConnectionIdentity,
  id: string,
  destination: string,
): Promise<void> {
  if (isDesktop) return invoke<void>("download_file", { identity, id, destination });
  if (!mockCurrent(identity)) throw { code: "stale_connection" };
  await wait(700);
}

export async function downloadRemoteFiles(
  identity: ConnectionIdentity,
  ids: string[],
  name: string,
  destination: string,
): Promise<void> {
  if (isDesktop) {
    return invoke<void>("download_files", { identity, ids, name, destination });
  }
  if (!mockCurrent(identity)) throw { code: "stale_connection" };
  await wait(700);
}

export async function pollDownloads(
  identity: ConnectionIdentity,
  after: number,
): Promise<DownloadPoll> {
  if (isDesktop) return invoke<DownloadPoll>("poll_downloads", { identity, after });
  return {
    events: [],
    fileRequestUploads: [],
    cursor: Math.floor(Date.now() / 1000),
  };
}

export async function pasteImage(): Promise<PickedImage | null> {
  if (isDesktop) return invoke<PickedImage | null>("paste_image");
  return { path: "/tmp/clipboard-demo.png", name: "clipboard-demo.png" };
}

export async function pasteText(): Promise<PickedImage | null> {
  if (isDesktop) return invoke<PickedImage | null>("paste_text");
  return { path: "/tmp/clipboard-demo.txt", name: "clipboard-demo.txt" };
}

export async function prepareArchive(paths: string[], name?: string): Promise<PickedImage> {
  if (isDesktop) return invoke<PickedImage>("prepare_archive", { paths, name: name ?? null });
  const cleaned = (name ?? "").trim().replace(/[\\/]/g, "-");
  const display = cleaned
    ? cleaned.toLowerCase().endsWith(".zip")
      ? cleaned
      : `${cleaned}.zip`
    : "gokapi-demo.zip";
  return { path: `${paths[0] ?? "archive"}.zip`, name: display };
}

export async function openPortal(url: string): Promise<void> {
  if (isDesktop) return invoke<void>("open_portal", { url });
  window.open(url, "_blank", "noopener");
}
