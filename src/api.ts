import { invoke } from "@tauri-apps/api/core";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import type {
  Bootstrap,
  BulkDeleteResult,
  CommandError,
  DeleteResult,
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
let mockKeyPresent = true;
let mockHistory: HistoryEntry[] = [];

function mockView(): Bootstrap {
  return {
    settings: { ...mockSettings },
    keyPresent: true,
    keySource: "keyring",
    history: mockHistory.map((entry) => ({ ...entry })),
    version: "0.1.0",
    connectionRevision: mockConnectionRevision,
    connectionSuspended: false,
  };
}

function withMockHistory(entries: HistoryEntry[]): HistoryEntry[] {
  return entries.map((entry) => ({
    ...entry,
    serverUrl: entry.serverUrl ?? mockSettings.serverUrl,
    connectionRevision: entry.connectionRevision ?? mockConnectionRevision,
  }));
}

const wait = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

export function isCommandError(value: unknown): value is CommandError {
  return typeof value === "object" && value !== null && typeof (value as CommandError).code === "string";
}

export function errorCode(value: unknown): string {
  return isCommandError(value) ? value.code : "unknown";
}

export async function copyText(text: string): Promise<void> {
  if (!isDesktop) {
    await navigator.clipboard.writeText(text);
    return;
  }
  try {
    await tauriWriteText(text);
  } catch {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      throw { code: "clipboard" };
    }
  }
}

export async function bootstrap(): Promise<Bootstrap> {
  if (isDesktop) return invoke<Bootstrap>("bootstrap");
  const wizard = window.location.search.includes("wizard");
  if (wizard) {
    return {
      settings: { ...mockSettings, serverUrl: mockSettings.serverUrl },
      keyPresent: false,
      keySource: null,
      history: [],
      version: "0.1.0",
      connectionRevision: null,
      connectionSuspended: false,
    };
  }
  return mockView();
}

export async function saveConnection(
  settings: Settings,
  apiKey: string,
  allowFileFallback: boolean,
  expectedRevision: string | null,
): Promise<SaveConnectionResult> {
  if (isDesktop) {
    return invoke<SaveConnectionResult>("save_connection", {
      settings,
      apiKey,
      allowFileFallback,
      expectedRevision,
    });
  }
  if (expectedRevision !== null && expectedRevision !== mockConnectionRevision) {
    throw { code: "stale_connection" };
  }
  if (!mockKeyPresent && !apiKey.trim()) {
    throw { code: "key_required" };
  }
  const connectionChanged =
    expectedRevision === null ||
    settings.serverUrl !== mockSettings.serverUrl ||
    apiKey.trim().length > 0;
  mockSettings = { ...settings };
  mockKeyPresent = true;
  if (connectionChanged) {
    mockConnectionRevision = `mock-${crypto.randomUUID()}`;
    mockHistory = [];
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
  if (job.connectionRevision !== mockConnectionRevision) {
    return {
      entry: null,
      stale: true,
      connectionRevision: job.connectionRevision,
    };
  }
  const entry: HistoryEntry = {
    id: crypto.randomUUID().slice(0, 12),
    name: job.isFolder ? `${job.name}.zip` : job.name,
    url: `https://files.example.com/d?id=${crypto.randomUUID().slice(0, 8)}`,
    time: new Date().toISOString(),
    serverUrl: mockSettings.serverUrl,
    connectionRevision: mockConnectionRevision,
  };
  mockHistory = withMockHistory([entry, ...mockHistory]);
  return {
    entry: mockHistory[0],
    stale: false,
    connectionRevision: mockConnectionRevision,
  };
}

export async function cancelUpload(id: string): Promise<void> {
  if (isDesktop) return invoke<void>("cancel_upload", { id });
}

export async function discardTemp(path: string): Promise<void> {
  if (isDesktop) return invoke<void>("discard_temp", { path });
}

export async function deleteRemote(id: string, connectionRevision: string): Promise<DeleteResult> {
  if (isDesktop) {
    return invoke<DeleteResult>("delete_remote", { id, connectionRevision });
  }
  if (connectionRevision !== mockConnectionRevision) {
    return { history: null, stale: true, connectionRevision };
  }
  mockHistory = mockHistory.filter((entry) => entry.id !== id);
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    stale: false,
    connectionRevision,
  };
}

export async function deleteRemoteMany(
  ids: string[],
  connectionRevision: string,
): Promise<BulkDeleteResult> {
  if (isDesktop) {
    return invoke<BulkDeleteResult>("delete_remote_many", { ids, connectionRevision });
  }
  if (connectionRevision !== mockConnectionRevision) {
    return {
      history: null,
      stale: true,
      connectionRevision,
      outcomes: ids.map((id) => ({ id, status: "notAttempted" as const })),
    };
  }
  const removed = new Set(ids);
  mockHistory = mockHistory.filter((entry) => !removed.has(entry.id));
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    stale: false,
    connectionRevision,
    outcomes: ids.map((id) => ({ id, status: "deleted" as const })),
  };
}

export async function syncHistory(connectionRevision: string): Promise<SyncResult> {
  if (isDesktop) return invoke<SyncResult>("sync_history", { connectionRevision });
  if (connectionRevision !== mockConnectionRevision) {
    return {
      history: null,
      logsAvailable: null,
      stale: true,
      connectionRevision,
    };
  }
  return {
    history: mockHistory.map((entry) => ({ ...entry })),
    logsAvailable: true,
    stale: false,
    connectionRevision,
  };
}

export async function pasteImage(): Promise<PickedImage | null> {
  if (isDesktop) return invoke<PickedImage | null>("paste_image");
  return { path: "/tmp/clipboard-demo.png", name: "clipboard-demo.png" };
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
