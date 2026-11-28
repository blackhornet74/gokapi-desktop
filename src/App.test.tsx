// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Bootstrap } from "./types";

const apiMocks = vi.hoisted(() => {
  const errorCode = (error: unknown) =>
    typeof error === "object" && error !== null && "code" in error
      ? String((error as { code: unknown }).code)
      : "unknown";
  return {
    isDesktop: false,
    bootstrap: vi.fn(),
    syncHistory: vi.fn(),
    saveConnection: vi.fn(),
    verifyServer: vi.fn(),
    openPortal: vi.fn(),
    copyText: vi.fn(),
    uploadFile: vi.fn(),
    cancelUpload: vi.fn(),
    discardTemp: vi.fn(),
    deleteRemote: vi.fn(),
    deleteRemoteMany: vi.fn(),
    pasteImage: vi.fn(),
    prepareArchive: vi.fn(),
    errorCode,
    isCommandError: (value: unknown) =>
      typeof value === "object" && value !== null && "code" in value,
  };
});

vi.mock("./api", () => apiMocks);
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: vi.fn(async () => () => {}) }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn(async () => false),
  requestPermission: vi.fn(async () => "denied"),
  sendNotification: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: vi.fn(async () => false),
  enable: vi.fn(async () => undefined),
  disable: vi.fn(async () => undefined),
}));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn() }));
vi.mock("@tauri-apps/plugin-updater", () => ({ check: vi.fn(async () => null) }));

import App from "./App";
import { disable as disableAutostart } from "@tauri-apps/plugin-autostart";

const boot: Bootstrap = {
  settings: {
    serverUrl: "https://files.example.com/",
    days: 5,
    downloads: 0,
    language: "en",
    refreshSeconds: 60,
  },
  keyPresent: true,
  keySource: "keyring",
  history: [],
  version: "0.1.0",
  connectionRevision: "revision-test",
  connectionSuspended: false,
};

const historyEntry = {
  id: "history-one",
  name: "history-one.pdf",
  url: "https://files.example.com/d?id=history-one",
  time: "2026-11-28T10:00:00Z",
  serverUrl: "https://files.example.com/",
  connectionRevision: "revision-test",
};

describe("App bootstrap transition", () => {
  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    apiMocks.bootstrap.mockResolvedValue(boot);
    apiMocks.syncHistory.mockResolvedValue({
      history: [],
      logsAvailable: false,
      stale: false,
      connectionRevision: "revision-test",
    });
    apiMocks.saveConnection.mockResolvedValue({
      connectionChanged: true,
      view: boot,
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
    document.body.innerHTML = "";
  });

  it("opens the main view after the initial bootstrap", async () => {
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(container.textContent).toContain("Gokapi Desktop");
    expect(container.textContent).toContain("Sent");

    await act(async () => {
      root.unmount();
    });
  });

  it("keeps the active history when a sync result is stale", async () => {
    apiMocks.bootstrap.mockResolvedValue({
      ...boot,
      history: [historyEntry],
    });
    apiMocks.syncHistory.mockResolvedValue({
      history: null,
      logsAvailable: null,
      stale: true,
      connectionRevision: "revision-test",
    });

    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(container.textContent).toContain("history-one.pdf");
    expect(container.textContent).not.toContain("The links sent end here");

    await act(async () => {
      root.unmount();
    });
  });

  it("does not apply a stale delete result to the active history", async () => {
    apiMocks.bootstrap.mockResolvedValue({
      ...boot,
      history: [historyEntry],
    });
    apiMocks.deleteRemote.mockResolvedValue({
      history: null,
      stale: true,
      connectionRevision: "revision-old",
    });
    window.confirm = vi.fn(() => true);

    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    const deleteButton = Array.from(container.querySelectorAll("button")).find(
      (button) => button.textContent === "Delete from server",
    );
    await act(async () => {
      deleteButton?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(apiMocks.deleteRemote).toHaveBeenCalledWith(
      "history-one",
      "revision-test",
    );
    expect(container.textContent).toContain("history-one.pdf");
    expect(container.textContent).toContain(
      "The active connection changed. The previous operation was not applied to the current connection.",
    );

    await act(async () => {
      root.unmount();
    });
  });

  it("opens the main view after completing the wizard", async () => {
    apiMocks.isDesktop = true;
    apiMocks.bootstrap
      .mockResolvedValueOnce({
        ...boot,
        keyPresent: false,
        keySource: null,
        history: [],
        connectionRevision: null,
      })
      .mockResolvedValue(boot);

    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<App />);
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(container.textContent).toContain("Connect your server");
    expect(container.textContent).toContain(
      "This update needs the connection to be confirmed once",
    );

    const inputs = container.querySelectorAll("input");
    expect(inputs[0].value).toBe("https://files.example.com/");
    const setValue = (input: HTMLInputElement, value: string) => {
      const setter = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      )?.set;
      setter?.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    };
    await act(async () => {
      setValue(inputs[0], "https://files.example.com");
      setValue(inputs[1], "key-for-the-test");
    });

    const continueButton = Array.from(container.querySelectorAll("button")).find(
      (button) => button.textContent === "Continue",
    );
    await act(async () => {
      continueButton?.click();
    });
    expect(container.textContent).toContain("Save and start");

    vi.mocked(disableAutostart).mockRejectedValueOnce(new Error("plugin unavailable"));
    const finishButton = Array.from(container.querySelectorAll("button")).find(
      (button) => button.textContent === "Save and start",
    );
    await act(async () => {
      finishButton?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(container.textContent).toContain("Gokapi Desktop");
    expect(container.textContent).toContain("Sent");
    expect(container.textContent).toContain(
      "Connection saved, but the autostart preference could not be updated.",
    );

    await act(async () => {
      root.unmount();
    });
    apiMocks.isDesktop = false;
  });
});
