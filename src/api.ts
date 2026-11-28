import { invoke } from "@tauri-apps/api/core";
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import type {
  Bootstrap,
  BulkDeleteResult,
  CommandError,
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
  serverUrl: "https://files.example.com",
  days: 5,
  downloads: 0,
  language: "en",
  refreshSeconds: 60,
};

let mockHistory: HistoryEntry[] = [
  {
    id: "h1",
    name: "handbook-2026.pdf",
    url: "https://files.example.com/d?id=h1",
    time: new Date(Date.now() - 1000 * 60 * 38).toISOString(),
    expiresAt: new Date(Date.now() + 3 * 24 * 60 * 60 * 1000).toISOString(),
    serverUrl: "https://files.example.com",
    connectionRevision: 0,
  },
  {
    id: "h2",
    name: "rack-photos.zip",
    url: "https://files.example.com/d?id=h2",
    time: new Date(Date.now() - 1000 * 60 * 60 * 5).toISOString(),
    expiresAt: null,
    serverUrl: "https://files.example.com",
    connectionRevision: 0,
  },
  {
    id: "h3",
    name: "quarterly-results.xlsx",
    url: "https://files.example.com/d?id=h3",
    time: new Date(Date.now() - 1000 * 60 * 60 * 26).toISOString(),
    expiresAt: new Date(Date.now() + 6 * 60 * 60 * 1000).toISOString(),
    serverUrl: "https://files.example.com",
    connectionRevision: 0,
  },
  {
    id: "h4",
    name: "design-assets.zip",
    url: "https://files.example.com/d?id=h4",
    time: new Date(Date.now() - 1000 * 60 * 60 * 50).toISOString(),
    expiresAt: new Date(Date.now() + 2 * 24 * 60 * 60 * 1000).toISOString(),
    serverUrl: "https://files.example.com",
    connectionRevision: 0,
  },
];
let mockConnectionRevision = 0;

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
  return {
    settings: wizard ? { ...mockSettings, serverUrl: "" } : mockSettings,
    keyPresent: !wizard,
    keySource: wizard ? null : "keyring",
    history: wizard ? [] : [...mockHistory],
    version: "0.1.0",
    connectionRevision: mockConnectionRevision,
  };
}

export async function saveConnection(
  settings: Settings,
  apiKey: string,
  allowFileFallback: boolean,
): Promise<SaveConnectionResult> {
  if (isDesktop) {
    return invoke<SaveConnectionResult>("save_connection", {
      settings,
      apiKey,
      allowFileFallback,
    });
  }
  if (settings.serverUrl !== mockSettings.serverUrl && !apiKey.trim()) {
    throw { code: "key_required" };
  }
  const connectionChanged =
    settings.serverUrl !== mockSettings.serverUrl || apiKey.trim().length > 0;
  mockSettings = settings;
  if (connectionChanged) {
    mockConnectionRevision += 1;
    mockHistory = [];
  }
  return { connectionChanged };
}

export async function verifyServer(serverUrl: string, apiKey: string): Promise<ServerInfo> {
  if (isDesktop) return invoke<ServerInfo>("verify_server", { serverUrl, apiKey });
  await wait(300);
  return { maxFileSizeMb: 2048, maxChunkSizeMb: 45, e2e: false };
}

export async function uploadFile(job: UploadJob): Promise<UploadResult> {
  if (isDesktop) return invoke<UploadResult>("upload_file", { job });
  await wait(700);
  const entry: HistoryEntry = {
    id: crypto.randomUUID().slice(0, 12),
    name: job.isFolder ? `${job.name}.zip` : job.name,
    url: `https://files.example.com/d?id=${crypto.randomUUID().slice(0, 8)}`,
    time: new Date().toISOString(),
    serverUrl: job.serverUrl,
    connectionRevision: mockConnectionRevision,
  };
  mockHistory = [entry, ...mockHistory];
  return { entry };
}

export async function cancelUpload(id: string): Promise<void> {
  if (isDesktop) return invoke<void>("cancel_upload", { id });
}

export async function discardTemp(path: string): Promise<void> {
  if (isDesktop) return invoke<void>("discard_temp", { path });
}

export async function deleteRemote(id: string, _serverUrl: string): Promise<HistoryEntry[]> {
  if (isDesktop) return invoke<HistoryEntry[]>("delete_remote", { id, serverUrl: _serverUrl });
  mockHistory = mockHistory.filter((entry) => entry.id !== id);
  return [...mockHistory];
}

export async function deleteRemoteMany(
  ids: string[],
  _serverUrl: string,
): Promise<BulkDeleteResult> {
  if (isDesktop) return invoke<BulkDeleteResult>("delete_remote_many", { ids, serverUrl: _serverUrl });
  const removed = new Set(ids);
  mockHistory = mockHistory.filter((entry) => !removed.has(entry.id));
  return { history: [...mockHistory], failed: [] };
}

export async function syncHistory(): Promise<SyncResult> {
  if (isDesktop) return invoke<SyncResult>("sync_history");
  return { history: [...mockHistory], logsAvailable: true };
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
