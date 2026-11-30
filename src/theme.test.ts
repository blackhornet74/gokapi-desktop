// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";

import { applyTheme, changeTheme, loadTheme } from "./theme";

beforeEach(() => {
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
});

describe("theme preference", () => {
  it("defaults to the system theme", () => {
    expect(loadTheme()).toBe("system");
    applyTheme(loadTheme());
    expect(document.documentElement.dataset.theme).toBeUndefined();
  });

  it("persists and applies an explicit light theme", () => {
    changeTheme("light");
    expect(loadTheme()).toBe("light");
    expect(window.localStorage.getItem("gokapi.theme")).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("applies a dark override regardless of the system preference", () => {
    changeTheme("dark");
    expect(loadTheme()).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("returns to the system theme and removes the override", () => {
    changeTheme("dark");
    changeTheme("system");
    expect(loadTheme()).toBe("system");
    expect(document.documentElement.dataset.theme).toBeUndefined();
  });

  it("ignores stored values that are not supported", () => {
    window.localStorage.setItem("gokapi.theme", "sepia");
    expect(loadTheme()).toBe("system");
  });
});
