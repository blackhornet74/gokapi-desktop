import { describe, expect, it } from "vitest";
import { dictionaries, formatBytes, translate, type Messages } from "./i18n";

function keys(messages: Messages, prefix = ""): string[] {
  return Object.entries(messages).flatMap(([key, value]) =>
    typeof value === "string"
      ? [`${prefix}${key}`]
      : keys(value, `${prefix}${key}.`),
  );
}

describe("formatBytes", () => {
  it("formats common sizes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1024)).toBe("1.00 KB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5.00 MB");
    expect(formatBytes(120 * 1024 * 1024)).toBe("120 MB");
  });

  it("rejects invalid values", () => {
    expect(formatBytes(-1)).toBe("—");
    expect(formatBytes(Number.NaN)).toBe("—");
  });
});

describe("dictionaries", () => {
  it("keeps English and Italian keys aligned", () => {
    expect(keys(dictionaries.it).sort()).toEqual(keys(dictionaries.en).sort());
  });
});

describe("translate", () => {
  it("returns localized strings with interpolation", () => {
    expect(translate("en", "days")).toBe("Expiry");
    expect(translate("it", "days")).toBe("Scadenza");
    expect(translate("en", "version", { version: "1.2.3" })).toBe("Version 1.2.3");
  });

  it("falls back to the key for missing entries", () => {
    expect(translate("en", "missing.key")).toBe("missing.key");
  });

  it("reports all bulk delete outcome groups", () => {
    const counts = {
      deleted: 1,
      alreadyAbsent: 2,
      failed: 3,
      notAttempted: 4,
    };
    expect(translate("en", "bulkDeleteSummary", counts)).toBe(
      "Deleted 1. Already absent: 2. Failed: 3. Not attempted: 4.",
    );
    expect(translate("it", "bulkDeleteSummary", counts)).toBe(
      "Eliminati 1. Già assenti: 2. Non riusciti: 3. Non tentati: 4.",
    );
  });
});
