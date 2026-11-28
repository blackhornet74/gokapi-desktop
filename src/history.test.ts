import { describe, expect, it } from "vitest";

import { lastDownloadState } from "./history";

describe("lastDownloadState", () => {
  it("distinguishes known, never and unavailable timestamps", () => {
    expect(lastDownloadState({ downloads: 2, lastDownload: "2026-11-28T10:00:00Z" })).toBe(
      "known",
    );
    expect(lastDownloadState({ downloads: 0, lastDownload: null })).toBe("never");
    expect(lastDownloadState({ downloads: 2, lastDownload: null })).toBe("unavailable");
  });
});
