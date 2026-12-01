import { describe, expect, it } from "vitest";

import { fileRequestUploadAlerts, firstDownloadAlerts, suggestedFileName } from "./downloads";
import type { DownloadEvent, FileRequestUploadEvent, HistoryEntry } from "./types";

const identity = {
  serverUrl: "https://files.example.com/",
  connectionRevision: "generation-a",
};

function entry(id: string, downloads: number): HistoryEntry {
  return {
    id,
    name: `${id}.pdf`,
    url: `https://files.example.com/d?id=${id}`,
    time: "2026-11-30T10:00:00Z",
    downloads,
    ...identity,
  };
}

function event(id: string, ip: string | null, downloadedAt = 100): DownloadEvent {
  return { id, name: `${id}.pdf`, ip, downloadedAt };
}

function upload(id: string, uploadedAt = 100): FileRequestUploadEvent {
  return {
    id,
    name: `${id}.pdf`,
    requestId: "request-1",
    requestName: "Team documents",
    uploadedAt,
  };
}

describe("suggestedFileName", () => {
  it("removes characters that are invalid in local file names", () => {
    expect(suggestedFileName(" report: final?.pdf ", "download")).toBe(
      "report- final-.pdf",
    );
    expect(suggestedFileName("... ", "download")).toBe("download");
  });
});

describe("fileRequestUploadAlerts", () => {
  it("returns each received file once in upload order", () => {
    const notified = new Set<string>();
    const alerts = fileRequestUploadAlerts(
      [upload("b", 102), upload("a", 101), upload("b", 103)],
      notified,
    );
    expect(alerts.map((event) => event.id)).toEqual(["a", "b"]);
    expect(notified.has("a")).toBe(true);
    expect(notified.has("b")).toBe(true);

    expect(fileRequestUploadAlerts([upload("a")], notified)).toEqual([]);
  });
});

describe("firstDownloadAlerts", () => {
  it("returns only the first download of a known file with no previous downloads", () => {
    const notified = new Set<string>();
    const alerts = firstDownloadAlerts(
      [entry("a", 0), entry("b", 1)],
      new Map([["a", true], ["b", false]]),
      [
        event("a", "203.0.113.8", 102),
        event("a", "203.0.113.7", 101),
        event("b", "203.0.113.9", 103),
        event("c", "203.0.113.10", 104),
      ],
      notified,
    );
    expect(alerts).toHaveLength(1);
    expect(alerts[0].id).toBe("a");
    expect(alerts[0].ip).toBe("203.0.113.7");
    expect(notified.has("a")).toBe(true);
    expect(notified.has("b")).toBe(false);
    expect(notified.has("c")).toBe(false);
  });

  it("does not notify twice and falls back to the history name", () => {
    expect(
      firstDownloadAlerts(
        [entry("a", 0)],
        new Map([["a", true]]),
        [event("a", "203.0.113.7")],
        new Set(["a"]),
      ),
    ).toEqual([]);
    const alerts = firstDownloadAlerts(
      [entry("a", 0)],
      new Map([["a", true]]),
      [{ ...event("a", "203.0.113.7"), name: "  " }],
      new Set(),
    );
    expect(alerts[0].name).toBe("a.pdf");
  });

  it("still notifies when a sync already updated the download count", () => {
    const alerts = firstDownloadAlerts(
      [entry("a", 1)],
      new Map([["a", true]]),
      [event("a", "203.0.113.7")],
      new Set(),
    );
    expect(alerts).toHaveLength(1);
    expect(alerts[0].id).toBe("a");
  });
});
