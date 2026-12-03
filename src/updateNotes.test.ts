// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";

import { savePendingReleaseNotes, takePendingReleaseNotes } from "./updateNotes";

const KEY = "gokapi.pendingReleaseNotes";
const release = { version: "0.1.7", notes: "### Added\n\n- Faster downloads" };

beforeEach(() => {
  window.localStorage.clear();
});

describe("pending release notes", () => {
  it("returns the notes saved for the version now running and clears them", () => {
    savePendingReleaseNotes(release);
    expect(takePendingReleaseNotes("0.1.7")).toEqual(release);
    expect(window.localStorage.getItem(KEY)).toBeNull();
    expect(takePendingReleaseNotes("0.1.7")).toBeNull();
  });

  it("discards notes saved for another version", () => {
    savePendingReleaseNotes(release);
    expect(takePendingReleaseNotes("0.1.6")).toBeNull();
    expect(window.localStorage.getItem(KEY)).toBeNull();
  });

  it("ignores malformed or empty notes", () => {
    window.localStorage.setItem(KEY, "{");
    expect(takePendingReleaseNotes("0.1.7")).toBeNull();
    savePendingReleaseNotes({ version: "0.1.7", notes: "  " });
    expect(takePendingReleaseNotes("0.1.7")).toBeNull();
  });
});
