import { describe, expect, it } from "vitest";

import { isInsecureHttp, sameServerUrl } from "./url";

describe("isInsecureHttp", () => {
  it("detects only plain HTTP URLs", () => {
    expect(isInsecureHttp("http://files.example.com")).toBe(true);
    expect(isInsecureHttp("HTTP://files.example.com")).toBe(true);
    expect(isInsecureHttp(" https://files.example.com ")).toBe(false);
    expect(isInsecureHttp("files.example.com")).toBe(false);
  });
});

describe("sameServerUrl", () => {
  it("ignores trailing slashes and surrounding spaces", () => {
    expect(sameServerUrl("https://files.example.com", "https://files.example.com/")).toBe(true);
    expect(sameServerUrl(" https://files.example.com/gokapi/ ", "https://files.example.com/gokapi")).toBe(
      true,
    );
    expect(sameServerUrl("https://files.example.com", "https://other.example.com")).toBe(false);
  });
});
