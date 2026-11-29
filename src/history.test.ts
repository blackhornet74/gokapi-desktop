import { describe, expect, it } from "vitest";

import { currentHistory, lastDownloadState } from "./history";

describe("lastDownloadState", () => {
  it("distinguishes known, never and unavailable timestamps", () => {
    expect(lastDownloadState({ downloads: 2, lastDownload: "2026-11-28T10:00:00Z" })).toBe(
      "known",
    );
    expect(lastDownloadState({ downloads: 0, lastDownload: null })).toBe("never");
    expect(lastDownloadState({ downloads: 2, lastDownload: null })).toBe("unavailable");
  });
});

describe("currentHistory", () => {
  const entry = {
    id: "one",
    name: "one.txt",
    url: "https://files.example.com/d?id=one",
    time: "2026-11-28T10:00:00Z",
  };

  it("keeps only entries from the active server generation", () => {
    expect(
      currentHistory(
        [
          { ...entry, serverUrl: "https://files.example.com/", connectionRevision: "revision-b" },
          {
            ...entry,
            id: "old",
            serverUrl: "https://old.example.com",
            connectionRevision: "revision-b",
          },
          {
            ...entry,
            id: "stale",
            serverUrl: "https://files.example.com",
            connectionRevision: "revision-a",
          },
          { ...entry, id: "other-base", serverUrl: "https://files.example.com/other/", connectionRevision: "revision-b" },
        ],
        { serverUrl: "https://files.example.com/", connectionRevision: "revision-b" },
      ).map((value) => value.id),
    ).toEqual(["one"]);
  });

  it("returns no legacy entry when the connection is not active", () => {
    expect(
      currentHistory(
        [{ ...entry, serverUrl: "https://files.example.com", connectionRevision: "revision-b" }],
        null,
      ),
    ).toEqual([]);
  });
});
