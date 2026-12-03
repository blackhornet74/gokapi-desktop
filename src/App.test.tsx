// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Bootstrap, DeleteResult, FileRequest, FileRequestList, PickedImage, SaveConnectionResult, SyncResult, UploadResult } from "./types";

const api = vi.hoisted(() => {
  // The real copy helper chooses its desktop branch at module load.
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  return {
    isDesktop: true,
    bootstrap: vi.fn(),
    syncHistory: vi.fn(),
    saveConnection: vi.fn(),
    openPortal: vi.fn(),
    uploadFile: vi.fn(),
    cancelUpload: vi.fn(),
    discardTemp: vi.fn(),
    deleteRemote: vi.fn(),
    deleteRemoteMany: vi.fn(),
    pasteImage: vi.fn(),
    pasteText: vi.fn(),
    pollDownloads: vi.fn(),
    prepareArchive: vi.fn(),
    listFileRequests: vi.fn(),
    saveFileRequest: vi.fn(),
    deleteFileRequest: vi.fn(),
    openPublicUrl: vi.fn(),
    chooseDownloadPath: vi.fn(),
    downloadRemote: vi.fn(),
    downloadRemoteFiles: vi.fn(),
    showMainWindow: vi.fn(),
    errorCode: (error: { code?: string }) => error?.code ?? "unknown",
  };
});
const plugin = vi.hoisted(() => ({
  isEnabled: vi.fn(),
  enable: vi.fn(),
  disable: vi.fn(),
  pick: vi.fn(),
  save: vi.fn(),
  check: vi.fn(),
  permission: vi.fn(),
  notify: vi.fn(),
  actionListener: vi.fn(),
  writeClipboard: vi.fn(),
}));
vi.mock("./api", async (importOriginal) => {
  const { copyText } = await importOriginal<typeof import("./api")>();
  return { ...api, copyText };
});
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: vi.fn(async () => () => {}) }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: plugin.pick, save: plugin.save }));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({ writeText: plugin.writeClipboard }));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: plugin.permission,
  requestPermission: vi.fn(async () => "denied"),
  sendNotification: plugin.notify,
  onAction: plugin.actionListener,
}));
vi.mock("@tauri-apps/plugin-autostart", () => plugin);
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn() }));
vi.mock("@tauri-apps/plugin-updater", () => ({ check: plugin.check }));

import App from "./App";

const url = "https://files.example.com/share/";
const a = { serverUrl: url, connectionRevision: "generation-a" };
const b = { serverUrl: url, connectionRevision: "generation-b" };
const first = { ...a, id: "same-id", name: "only-a.pdf", url: `${url}d?id=same-id`, time: "2026-11-28T10:00:00Z" };
const second = { ...first, ...b, name: "only-b.pdf" };
const boot: Bootstrap = {
  settings: { serverUrl: url, days: 14, downloads: 7, language: "en", refreshSeconds: 0 },
  keyPresent: true,
  keySource: "keyring",
  history: [first],
  version: "0.1.0",
  connectionRevision: a.connectionRevision,
  connectionSuspended: false,
  connectionBlocked: false,
  historyDurable: true,
  historyRevision: 0,
};
const wizard: Bootstrap = { ...boot, keyPresent: false, keySource: null, history: [], connectionRevision: null, historyDurable: false };
const newConnection: SaveConnectionResult = {
  connectionChanged: true,
  view: { ...boot, connectionRevision: b.connectionRevision, history: [second] },
};
const historyA: SyncResult = {
  history: [first], stale: false, identity: a, logsAvailable: true, historyDurable: true, historyRevision: 1,
};
const historyB: SyncResult = { ...historyA, history: [second], identity: b };
const emptyA: DeleteResult = { ...historyA, history: [], historyRevision: 2 };
const fileRequest: FileRequest = {
  id: "request-1",
  name: "Team documents",
  notes: "Upload the final revisions here.",
  expiry: 0,
  maxFiles: 20,
  maxSize: 512,
  uploadedFiles: 2,
  totalFileSize: 2_400_000,
  creationDate: 100,
  lastUpload: 200,
  publicUrl: `${url}publicUpload?id=request-1&key=fixture-request-key`,
  files: [
    {
      id: "request-file-1",
      name: "contract.pdf",
      sizeBytes: 1_400_000,
      uploadDate: 150,
    },
    {
      id: "request-file-2",
      name: "notes.txt",
      sizeBytes: 1_000_000,
      uploadDate: 100,
    },
  ],
};

function pending<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let actionHandler: ((event: { actionId: string }) => void) | undefined;
const text = () => container.textContent ?? "";
function button(label: string, scope: ParentNode = container) {
  const match = [...scope.querySelectorAll("button")].find((candidate) => candidate.textContent?.trim() === label);
  if (!match) throw new Error(`Missing button: ${label}`);
  return match;
}
async function click(label: string, scope?: ParentNode) {
  await act(async () => button(label, scope).click());
}
async function mount() {
  await act(async () => root.render(<App />));
}
async function inputValue(input: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function textareaValue(textarea: HTMLTextAreaElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
  await act(async () => {
    setter.call(textarea, value);
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function flush() {
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0));
  });
}
async function credential(scope: ParentNode) {
  await inputValue(scope.querySelector<HTMLInputElement>("input[type=password]")!, "test-fixture");
}
async function toggleAutostart(scope: ParentNode) {
  const input = [...scope.querySelectorAll<HTMLInputElement>("input[type=checkbox]")]
    .find((candidate) => candidate.closest("label")?.textContent?.includes("Start with the system"));
  if (!input) throw new Error("Missing autostart checkbox");
  await act(async () => input.click());
}
async function saveSettings(rotate = true) {
  await click("Settings");
  const dialog = container.querySelector("[role=dialog]")!;
  if (rotate) await credential(dialog);
  await click("Save", dialog);
}

beforeEach(() => {
  vi.resetAllMocks();
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  api.bootstrap.mockResolvedValue(boot);
  api.syncHistory.mockImplementation(async (identity) => identity.connectionRevision === a.connectionRevision ? historyA : historyB);
  api.pollDownloads.mockResolvedValue({ events: [], fileRequestUploads: [], cursor: 1 });
  api.saveConnection.mockResolvedValue(newConnection);
  api.listFileRequests.mockResolvedValue({ requests: [fileRequest], filesAvailable: true });
  api.saveFileRequest.mockImplementation(async (_identity, draft) => ({
    ...fileRequest,
    ...draft,
    id: draft.id ?? "request-2",
    name: draft.name || "Unnamed request",
    publicUrl: `${url}publicUpload?id=${draft.id ?? "request-2"}&key=fixture-request-key`,
  }));
  api.deleteFileRequest.mockResolvedValue(undefined);
  api.chooseDownloadPath.mockResolvedValue("C:\\downloads\\file.bin");
  api.downloadRemote.mockResolvedValue(undefined);
  api.downloadRemoteFiles.mockResolvedValue(undefined);
  api.showMainWindow.mockResolvedValue(undefined);
  actionHandler = undefined;
  plugin.actionListener.mockImplementation(async (handler) => {
    actionHandler = handler;
    return {
      plugin: "notification",
      event: "actionPerformed",
      channelId: 1,
      unregister: vi.fn(async () => {}),
    };
  });
  plugin.isEnabled.mockResolvedValue(false);
  vi.stubGlobal("confirm", vi.fn(() => true));
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.useRealTimers();
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("bootstrap and migration", () => {
  it("opens the main view after bootstrap", async () => {
    await mount();
    expect(text()).toContain("Gokapi Desktop");
    expect(text()).toContain("only-a.pdf");
    expect(api.syncHistory).toHaveBeenCalledWith(a);
  });

  it("opens the full-height Sent view from its tab", async () => {
    await mount();
    expect(container.querySelector(".sent-view")).toBeNull();
    await click("Sent");
    const sent = container.querySelector(".sent-view");
    expect(sent).not.toBeNull();
    expect(sent?.textContent).toContain("only-a.pdf");
    expect(container.querySelector(".desk")).toBeNull();
    await click("Send");
    expect(container.querySelector(".sent-view")).toBeNull();
    expect(container.querySelector(".desk")).not.toBeNull();
  });

  it.each(["network", "forbidden"])("preserves settings and autostart, then shows unavailable sync (%s)", async (code) => {
    api.bootstrap.mockResolvedValue(wizard);
    api.syncHistory.mockRejectedValue({ code });
    api.saveConnection.mockResolvedValue({ ...newConnection, view: { ...newConnection.view, history: [] } });
    plugin.isEnabled.mockResolvedValue(true);
    await mount();
    expect(text()).toContain("This update needs the connection to be confirmed once");
    expect(container.querySelector<HTMLInputElement>("input[type=url]")?.value).toBe(url);
    expect(api.syncHistory).not.toHaveBeenCalled();
    await credential(container);
    await click("Continue");
    expect(container.querySelector<HTMLInputElement>("input[type=checkbox]")?.checked).toBe(true);
    await click("Save and start");
    expect(api.saveConnection.mock.calls[0][0]).toEqual(boot.settings);
    expect(api.syncHistory).toHaveBeenCalledWith(b);
    expect(text()).toContain("Sent");
    expect(container.querySelector(".sync-warning")).not.toBeNull();
    expect(container.querySelector(".history li")).toBeNull();
    expect(plugin.disable).not.toHaveBeenCalled();
    expect(plugin.enable).not.toHaveBeenCalled();
    api.syncHistory.mockResolvedValue(historyB);
    await click("Refresh");
    expect(text()).toContain("only-b.pdf");
    expect(container.querySelector(".sync-warning")).toBeNull();
  });

  it("does not offer to overwrite a blocked manifest", async () => {
    api.bootstrap.mockResolvedValue({ ...wizard, connectionBlocked: true, connectionSuspended: true });
    await mount();
    expect(container.querySelector("input[type=password]")).toBeNull();
    expect(api.syncHistory).not.toHaveBeenCalled();
    api.bootstrap.mockResolvedValue(boot);
    await click("Retry");
    expect(text()).toContain("only-a.pdf");
  });
});

describe("transition and history intent", () => {
  it("ignores an old empty result and keeps the new sync indicator", async () => {
    const oldSync = pending<SyncResult>();
    const save = pending<SaveConnectionResult>();
    const newSync = pending<SyncResult>();
    api.syncHistory.mockReturnValueOnce(oldSync.promise).mockReturnValueOnce(newSync.promise);
    api.saveConnection.mockReturnValueOnce(save.promise);
    await mount();
    await saveSettings();
    expect(button("Add files…").disabled).toBe(true);
    expect(text()).toContain("only-a.pdf");
    await act(async () => save.resolve(newConnection));
    expect(api.syncHistory).toHaveBeenLastCalledWith(b);
    await act(async () => oldSync.resolve({ ...historyA, history: [] }));
    expect(text()).toContain("only-b.pdf");
    expect(button("Syncing…").disabled).toBe(true);
    await act(async () => newSync.resolve(historyB));
  });

  it("does not apply an A refresh while its replacement is in progress", async () => {
    const oldSync = pending<SyncResult>();
    const save = pending<SaveConnectionResult>();
    api.syncHistory.mockReturnValueOnce(oldSync.promise);
    api.saveConnection.mockReturnValueOnce(save.promise);
    await mount();
    await saveSettings();
    await act(async () => oldSync.resolve({ ...historyA, history: [] }));
    expect(text()).toContain("only-a.pdf");
    await act(async () => save.resolve(newConnection));
    expect(text()).toContain("only-b.pdf");
  });

  it("ignores a late sync error from A", async () => {
    const old = pending<SyncResult>();
    api.syncHistory.mockReturnValueOnce(old.promise);
    await mount();
    await saveSettings();
    await act(async () => old.reject({ code: "forbidden" }));
    expect(text()).toContain("only-b.pdf");
    expect(container.querySelector(".sync-warning")).toBeNull();
  });

  it("drops an open confirmation and resets selection even if the new account has the same ID", async () => {
    const confirmation = pending<boolean>();
    vi.mocked(window.confirm).mockImplementationOnce(() => confirmation.promise as unknown as boolean);
    await mount();
    await act(async () => container.querySelector<HTMLInputElement>(".history-check")!.click());
    await click("Delete from server");
    await saveSettings();
    await act(async () => confirmation.resolve(true));
    expect(api.deleteRemote).not.toHaveBeenCalled();
    expect(container.querySelector<HTMLInputElement>(".history-check")?.checked).toBe(false);
    expect(text()).toContain("only-b.pdf");
  });

  it.each(["empty", "error"])("ignores a late admitted delete (%s) under B", async (outcome) => {
    const deletion = pending<DeleteResult>();
    api.deleteRemote.mockReturnValue(deletion.promise);
    await mount();
    await click("Delete from server");
    expect(api.deleteRemote).toHaveBeenCalledWith(first.id, a);
    await saveSettings();
    await act(async () => {
      if (outcome === "error") deletion.reject({ code: "forbidden" });
      else deletion.resolve(emptyA);
    });
    expect(text()).toContain("only-b.pdf");
    expect(container.querySelector(".toast")).toBeNull();
  });

  it("preserves a deletion and requeues a sync when the first sync conflicts", async () => {
    const sync = pending<SyncResult>();
    api.syncHistory.mockResolvedValueOnce(historyA).mockReturnValueOnce(sync.promise)
      .mockResolvedValueOnce({ ...historyA, history: [], historyRevision: 3 });
    api.deleteRemote.mockResolvedValue(emptyA);
    await mount();
    await click("Refresh");
    await click("Delete from server");
    await act(async () => {
      sync.resolve({ ...historyA, history: null, stale: true, historyRevision: null });
      await new Promise((resolve) => window.setTimeout(resolve, 20));
    });
    expect(api.syncHistory).toHaveBeenCalledTimes(3);
    expect(text()).not.toContain("only-a.pdf");
  });

  it("releases a ZIP prepared for a previous connection without enqueuing it", async () => {
    const archive = pending<PickedImage>();
    plugin.pick.mockResolvedValue(["C:\\one.txt", "C:\\two.txt"]);
    api.prepareArchive.mockReturnValue(archive.promise);
    await mount();
    await click("Add files…");
    await click("One ZIP");
    await saveSettings();
    await act(async () => archive.resolve({ path: "temporary.zip", name: "temporary.zip" }));
    expect(api.discardTemp).toHaveBeenCalledWith("temporary.zip");
    expect(api.uploadFile).not.toHaveBeenCalled();
  });

  it("discards an image returned after the connection changes", async () => {
    const image = pending<PickedImage>();
    api.pasteImage.mockReturnValue(image.promise);
    await mount();
    await click("Paste image");
    await saveSettings();
    await act(async () => image.resolve({ path: "temporary.png", name: "temporary.png" }));
    expect(api.discardTemp).toHaveBeenCalledWith("temporary.png");
    expect(api.uploadFile).not.toHaveBeenCalled();
  });

  it("enqueues pasted text as a temporary file", async () => {
    api.pasteText.mockResolvedValue({ path: "clipboard.txt", name: "clipboard.txt" });
    api.uploadFile.mockResolvedValue({
      ...historyA,
      entry: { ...first, name: "clipboard.txt" },
    });
    await mount();
    await click("Paste text");
    expect(api.uploadFile).toHaveBeenCalledTimes(1);
    expect(api.uploadFile.mock.calls[0][0]).toMatchObject({
      path: "clipboard.txt",
      name: "clipboard.txt",
      temporary: true,
    });
  });

  it("reports an empty clipboard when there is no text", async () => {
    api.pasteText.mockResolvedValue(null);
    await mount();
    await click("Paste text");
    expect(text()).toContain("The clipboard does not contain text.");
  });

  it("invalidates queued A jobs and lets B upload before the old job finishes", async () => {
    const oldUpload = pending<UploadResult>();
    api.uploadFile.mockReturnValueOnce(oldUpload.promise)
      .mockResolvedValueOnce({ ...historyB, entry: second });
    plugin.pick.mockResolvedValueOnce(["C:\\one.txt", "C:\\two.txt"])
      .mockResolvedValueOnce(["C:\\b.txt"]);
    await mount();
    await click("Add files…");
    await click("Separate files");
    expect(api.uploadFile).toHaveBeenCalledTimes(1);
    await saveSettings();
    await click("Add files…");
    expect(api.uploadFile).toHaveBeenCalledTimes(2);
    expect(api.uploadFile.mock.calls[1][0].identity).toEqual(b);
    await act(async () => oldUpload.resolve({ ...historyA, entry: { ...first, url: `${url}d?id=old-upload` } }));
    expect(plugin.writeClipboard).toHaveBeenCalledTimes(1);
    expect(plugin.writeClipboard).toHaveBeenCalledWith(second.url);
    expect(text()).not.toContain("only-a.pdf");
  });

  it("retains the in-flight and queued jobs when only preferences are saved", async () => {
    const upload = pending<UploadResult>();
    const other = { ...first, id: "other", name: "other.pdf" };
    plugin.pick.mockResolvedValue(["C:\\one.txt", "C:\\two.txt"]);
    api.uploadFile.mockReturnValueOnce(upload.promise)
      .mockResolvedValueOnce({ ...historyA, entry: other, history: [first, other], historyRevision: 3 });
    api.saveConnection.mockResolvedValue({ view: { ...boot, historyRevision: 1 }, connectionChanged: false });
    await mount();
    await click("Add files…");
    await click("Separate files");
    await saveSettings(false);
    await act(async () => upload.resolve({ ...historyA, entry: first, historyRevision: 2 }));
    expect(api.uploadFile).toHaveBeenCalledTimes(2);
    expect(api.uploadFile.mock.calls.every(([job]) => job.identity.connectionRevision === a.connectionRevision)).toBe(true);
    expect(text()).toContain("other.pdf");
    expect(text()).toContain("only-a.pdf");
  });

  it("does not show a copy toast or notification when a batch clipboard call finishes under B", async () => {
    const copy = pending<void>();
    plugin.writeClipboard.mockReturnValue(copy.promise);
    api.uploadFile.mockResolvedValue({ ...historyA, entry: first });
    plugin.pick.mockResolvedValue(["C:\\one.txt"]);
    plugin.permission.mockResolvedValue(true);
    await mount();
    await click("Add files…");
    expect(plugin.writeClipboard).toHaveBeenCalledWith(first.url);
    await saveSettings();
    await act(async () => copy.resolve());
    expect(container.querySelector(".toast")).toBeNull();
    expect(plugin.notify).not.toHaveBeenCalled();
  });

  it.each([
    ["automatic", "rotation"],
    ["manual", "rotation"],
    ["automatic", "current"],
  ] as const)("checks the connection at the %s clipboard fallback (%s)", async (copy, scenario) => {
    const primary = pending<void>();
    plugin.writeClipboard.mockReturnValueOnce(primary.promise);
    plugin.permission.mockResolvedValue(true);
    const browserWrite = vi.fn(async () => {});
    vi.stubGlobal("navigator", { clipboard: { writeText: browserWrite } });
    api.uploadFile.mockResolvedValue({ ...historyA, entry: first });
    plugin.pick.mockResolvedValue(["C:\\one.txt"]);

    await mount();
    await click(copy === "automatic" ? "Add files…" : "Copy link");
    expect(plugin.writeClipboard).toHaveBeenCalledExactlyOnceWith(first.url);
    if (scenario === "rotation") {
      await saveSettings();
      expect(text()).toContain("only-b.pdf");
    }

    await act(async () => primary.reject(new Error("clipboard plugin unavailable")));

    if (scenario === "rotation") {
      expect(browserWrite).not.toHaveBeenCalled();
      expect(container.querySelector(".toast")).toBeNull();
      expect(plugin.notify).not.toHaveBeenCalled();
    } else {
      expect(browserWrite).toHaveBeenCalledExactlyOnceWith(first.url);
      expect(text()).toContain("Link copied");
    }
  });
});

describe("autostart and updates", () => {
  it.each([
    ["wizard", false], ["wizard", true], ["settings", false], ["settings", true],
  ] as const)("%s remains usable when applying autostart %s fails", async (context, value) => {
    const selectedPlugin = value ? plugin.enable : plugin.disable;
    selectedPlugin.mockRejectedValue(new Error("plugin unavailable"));
    if (context === "wizard") {
      api.bootstrap.mockResolvedValue({ ...wizard, settings: { ...wizard.settings, serverUrl: "" } });
      await mount();
      await inputValue(container.querySelector("input[type=url]")!, url);
      await credential(container);
      await click("Continue");
      if (value) await toggleAutostart(container);
      await click("Save and start");
    } else {
      await mount();
      await click("Settings");
      const dialog = container.querySelector("[role=dialog]")!;
      if (value) await toggleAutostart(dialog);
      await click("Save", dialog);
    }
    expect(api.saveConnection).toHaveBeenCalledTimes(1);
    expect(selectedPlugin).toHaveBeenCalledTimes(1);
    expect(text()).toContain("Connection saved, but the autostart preference could not be updated.");
    expect(text()).toContain("only-b.pdf");
    expect(container.querySelector("[role=dialog]")).toBeNull();
  });

  it("waits for bootstrap after a lost response and does not resend the key or apply autostart", async () => {
    const recovery = pending<Bootstrap>();
    api.saveConnection.mockRejectedValue({ code: "unknown" });
    api.bootstrap.mockResolvedValueOnce(boot).mockReturnValueOnce(recovery.promise);
    await mount();
    await saveSettings();
    expect(button("Close").disabled).toBe(true);
    expect(api.bootstrap).toHaveBeenCalledTimes(2);
    await act(async () => recovery.resolve(newConnection.view));
    expect(text()).toContain("only-b.pdf");
    expect(api.saveConnection).toHaveBeenCalledTimes(1);
    expect(plugin.disable).not.toHaveBeenCalled();
    expect(plugin.enable).not.toHaveBeenCalled();
  });

  it("checks for updates without saving", async () => {
    await mount();
    await click("Settings");
    await click("Check for updates");
    expect(plugin.check).toHaveBeenCalledTimes(1);
    expect(api.saveConnection).not.toHaveBeenCalled();
  });

  it("arms a periodic update check while the app stays open", async () => {
    const interval = vi.spyOn(window, "setInterval");
    plugin.check.mockResolvedValue(null);
    await mount();
    expect(interval).toHaveBeenCalledWith(expect.any(Function), 6 * 60 * 60 * 1000);
  });

  it("rechecks when the window returns and respects a dismissed version", async () => {
    vi.useFakeTimers();
    plugin.check.mockResolvedValue({
      version: "9.9.9",
      body: "Release notes",
      downloadAndInstall: vi.fn(),
      close: vi.fn(),
    });
    await mount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(text()).toContain("Version 9.9.9 is available.");
    await click("Later");
    expect(text()).not.toContain("9.9.9");

    vi.useRealTimers();
    let now = Date.now();
    vi.spyOn(Date, "now").mockImplementation(() => now);
    const focusedLater = async (minutes: number) => {
      now += minutes * 60 * 1000;
      await act(async () => {
        window.dispatchEvent(new Event("focus"));
      });
    };
    await focusedLater(31);
    expect(plugin.check).toHaveBeenCalledTimes(2);
    expect(text()).not.toContain("9.9.9");
    await focusedLater(7 * 60);
    expect(plugin.check).toHaveBeenCalledTimes(3);
    expect(text()).toContain("Version 9.9.9 is available.");
  });
});

describe("release notes", () => {
  it("shows the changelog of the installed version once", async () => {
    window.localStorage.setItem("gokapi.pendingReleaseNotes", JSON.stringify({
      version: "0.1.0",
      notes: "### Added\n\n- Faster downloads\n- New theme",
    }));
    await mount();
    const dialog = container.querySelector("[role=dialog]")!;
    expect(dialog.textContent).toContain("What's new in version 0.1.0");
    expect(dialog.textContent).toContain("Faster downloads");
    expect(dialog.textContent).toContain("New theme");
    await click("Close", dialog);
    expect(container.querySelector("[role=dialog]")).toBeNull();
    expect(window.localStorage.getItem("gokapi.pendingReleaseNotes")).toBeNull();
  });

  it("remembers the changelog before installing an update", async () => {
    vi.useFakeTimers();
    plugin.check.mockResolvedValue({
      version: "9.9.9",
      body: "- Faster downloads",
      downloadAndInstall: vi.fn(),
      close: vi.fn(),
    });
    await mount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    await click("Update and restart");
    expect(JSON.parse(window.localStorage.getItem("gokapi.pendingReleaseNotes")!)).toEqual({
      version: "9.9.9",
      notes: "- Faster downloads",
    });
  });
});

describe("appearance", () => {
  it.each(["light", "christmas"])("applies and persists the %s theme without saving the connection", async (preference) => {
    await mount();
    await click("Settings");
    const dialog = container.querySelector("[role=dialog]")!;
    const theme = [...dialog.querySelectorAll("select")].find((select) =>
      [...select.options].some((option) => option.value === "system"),
    )!;
    await act(async () => {
      theme.value = preference;
      theme.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(document.documentElement.dataset.theme).toBe(preference);
    expect(window.localStorage.getItem("gokapi.theme")).toBe(preference);
    expect(api.saveConnection).not.toHaveBeenCalled();
  });
});

describe("download alerts", () => {
  it("notifies the first download with the client address", async () => {
    vi.useFakeTimers();
    plugin.permission.mockResolvedValue(true);
    api.pollDownloads.mockImplementation(async (_identity, after) =>
      after === 0
        ? { events: [], fileRequestUploads: [], cursor: 100 }
        : {
            events: [
              {
                id: first.id,
                name: first.name,
                ip: "203.0.113.7",
                downloadedAt: 101,
              },
            ],
            fileRequestUploads: [],
            cursor: 101,
          },
    );
    await mount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_000);
    });
    expect(plugin.notify).toHaveBeenCalledWith({
      title: "File downloaded",
      body: "only-a.pdf — from 203.0.113.7",
    });
  });

  it("notifies each file uploaded to a file request only once", async () => {
    vi.useFakeTimers();
    plugin.permission.mockResolvedValue(true);
    const event = {
      id: "guest-file",
      name: "contract.pdf",
      requestId: "request-1",
      requestName: "Team documents",
      uploadedAt: 101,
    };
    api.pollDownloads.mockImplementation(async (_identity, after) =>
      after === 0
        ? { events: [], fileRequestUploads: [], cursor: 100 }
        : { events: [], fileRequestUploads: [event], cursor: 101 },
    );
    await mount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(plugin.notify).toHaveBeenCalledTimes(1);
    expect(plugin.notify).toHaveBeenCalledWith({
      title: "File received",
      body: "contract.pdf — file request “Team documents”",
    });
  });
});

describe("notification actions", () => {
  it("brings the main window forward when a notification is clicked", async () => {
    await mount();
    await flush();
    expect(actionHandler).toBeTypeOf("function");
    await act(async () => {
      actionHandler?.({ actionId: "tap" });
    });
    expect(api.showMainWindow).toHaveBeenCalledTimes(1);
    await act(async () => {
      actionHandler?.({ actionId: "other" });
    });
    expect(api.showMainWindow).toHaveBeenCalledTimes(1);
  });
});

describe("downloads", () => {
  it("downloads a Sent file to the selected path", async () => {
    await mount();
    await click("Download");
    await flush();
    expect(api.chooseDownloadPath).toHaveBeenCalledWith("only-a.pdf", "Save file");
    expect(api.downloadRemote).toHaveBeenCalledWith(
      a,
      first.id,
      "C:\\downloads\\file.bin",
    );
    expect(text()).toContain("Saved to C:\\downloads\\file.bin");
  });
});

describe("file requests", () => {
  it("lists requests and exposes copy, open and delete actions", async () => {
    await mount();
    await click("File requests");
    await flush();
    expect(api.listFileRequests).toHaveBeenCalledWith(a);
    expect(text()).toContain("Team documents");
    expect(text()).toContain("2 of 20 files");
    expect(text()).toContain("max 512 MB per file");
    expect(text()).toContain("contract.pdf");
    expect(text()).toContain("notes.txt");

    const row = [...container.querySelectorAll("li.request-file")].find((item) =>
      item.textContent?.includes("contract.pdf"),
    )!;
    await act(async () => button("Download", row).click());
    await flush();
    expect(api.chooseDownloadPath).toHaveBeenCalledWith("contract.pdf", "Save file");
    expect(api.downloadRemote).toHaveBeenCalledWith(
      a,
      "request-file-1",
      "C:\\downloads\\file.bin",
    );

    await click("Download all (ZIP)");
    await flush();
    expect(api.downloadRemoteFiles).toHaveBeenCalledWith(
      a,
      fileRequest.files.map((file) => file.id),
      fileRequest.name,
      "C:\\downloads\\file.bin",
    );

    await click("Copy link");
    expect(plugin.writeClipboard).toHaveBeenCalledWith(fileRequest.publicUrl);

    await click("Open upload page");
    expect(api.openPublicUrl).toHaveBeenCalledWith(fileRequest.publicUrl);

    await click("Delete");
    expect(api.deleteFileRequest).toHaveBeenCalledWith(a, fileRequest.id);
    await flush();
    expect(text()).not.toContain("Team documents");
  });

  it("keeps received files when a request is edited", async () => {
    api.saveFileRequest.mockResolvedValueOnce({
      ...fileRequest,
      name: "Renamed request",
      files: [],
    });
    await mount();
    await click("File requests");
    await flush();
    const row = [...container.querySelectorAll("li.request-item")][0];
    await act(async () => button("Edit", row).click());
    const dialog = container.querySelector("[role=dialog]")!;
    await inputValue(
      dialog.querySelector<HTMLInputElement>("input:not([type])")!,
      "Renamed request",
    );
    await click("Save", dialog);
    await flush();
    expect(text()).toContain("Renamed request");
    expect(text()).toContain("contract.pdf");
  });

  it("does not restore a request from a list that started before deletion", async () => {
    const stale = pending<FileRequestList>();
    api.listFileRequests
      .mockResolvedValueOnce({ requests: [fileRequest], filesAvailable: true })
      .mockReturnValueOnce(stale.promise);
    await mount();
    await click("File requests");
    await flush();
    await click("Refresh");
    await click("Delete");
    await act(async () => {
      stale.resolve({ requests: [fileRequest], filesAvailable: true });
      await new Promise((resolve) => window.setTimeout(resolve, 0));
    });
    expect(text()).not.toContain("Team documents");
  });

  it("creates a request from the dialog", async () => {
    await mount();
    await click("File requests");
    await flush();
    await click("New request");
    const dialog = container.querySelector("[role=dialog]")!;
    const nameInput = dialog.querySelector<HTMLInputElement>("input:not([type])")!;
    expect(document.activeElement).toBe(nameInput);
    await inputValue(nameInput, "Review files");
    await textareaValue(
      dialog.querySelector<HTMLTextAreaElement>("textarea")!,
      "Send the signed copies.",
    );
    await click("Save", dialog);
    expect(api.saveFileRequest).toHaveBeenCalledWith(
      a,
      expect.objectContaining({
        name: "Review files",
        notes: "Send the signed copies.",
      }),
    );
    await flush();
    expect(container.querySelector("[role=dialog]")).toBeNull();
    expect(text()).toContain("Review files");
  });

  it("explains when the API key cannot manage file requests", async () => {
    api.listFileRequests.mockRejectedValue({ code: "unauthorized" });
    await mount();
    await click("File requests");
    await flush();
    expect(text()).toContain(
      "File requests need the Manage file requests permission on the API key.",
    );
    expect(text()).toContain("Add it in Gokapi under API");
  });
});
