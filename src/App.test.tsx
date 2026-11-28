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
  connectionRevision: 0,
};

describe("App bootstrap transition", () => {
  beforeEach(() => {
    apiMocks.bootstrap.mockResolvedValue(boot);
    apiMocks.syncHistory.mockResolvedValue({ history: [], logsAvailable: false });
    apiMocks.saveConnection.mockResolvedValue({ connectionChanged: true });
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

  it("opens the main view after completing the wizard", async () => {
    apiMocks.bootstrap
      .mockResolvedValueOnce({
        ...boot,
        settings: { ...boot.settings, serverUrl: "" },
        keyPresent: false,
        keySource: null,
        history: [],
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

    const inputs = container.querySelectorAll("input");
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

    const finishButton = Array.from(container.querySelectorAll("button")).find(
      (button) => button.textContent === "Save and start",
    );
    await act(async () => {
      finishButton?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(container.textContent).toContain("Gokapi Desktop");
    expect(container.textContent).toContain("Sent");

    await act(async () => {
      root.unmount();
    });
  });
});
