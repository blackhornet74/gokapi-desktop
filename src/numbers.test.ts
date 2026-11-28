import { describe, expect, it } from "vitest";

import { clampUploadLimit } from "./numbers";

describe("clampUploadLimit", () => {
  it("keeps whole numbers in range", () => {
    expect(clampUploadLimit("5")).toBe(5);
    expect(clampUploadLimit(0)).toBe(0);
    expect(clampUploadLimit("100001")).toBe(100000);
  });

  it("rejects fractions and invalid values", () => {
    expect(clampUploadLimit("1.9")).toBe(1);
    expect(clampUploadLimit("-3")).toBe(0);
    expect(clampUploadLimit("not-a-number")).toBe(0);
    expect(clampUploadLimit(Number.NaN)).toBe(0);
  });
});
