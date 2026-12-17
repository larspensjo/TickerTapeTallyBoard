// @vitest-environment jsdom

import { afterEach, expect, it, vi } from "vitest";
import { loadReturnMethod, saveReturnMethod } from "./returnMethodPreference";

const KEY = "gains.returnMethod";

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.removeItem(KEY);
});

// Red until Phase 5b (recorded on 740b5f8): loadReturnMethod throws not implemented.
it.fails("stored raw method strings are read and written unchanged", () => {
  localStorage.removeItem(KEY);
  expect(loadReturnMethod()).toBe("xirr");

  for (const raw of ["simple", "modified_dietz"] as const) {
    localStorage.setItem(KEY, raw);
    expect(loadReturnMethod()).toBe(raw);
    localStorage.removeItem(KEY);
    saveReturnMethod(raw);
    expect(localStorage.getItem(KEY)).toBe(raw);
  }

  for (const raw of ["unknown", '"simple"']) {
    localStorage.setItem(KEY, raw);
    expect(loadReturnMethod()).toBe("xirr");
  }

  const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new DOMException("Storage access denied", "SecurityError");
  });
  expect(loadReturnMethod()).toBe("xirr");
  read.mockRestore();

  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage quota exceeded", "QuotaExceededError");
  });
  expect(() => saveReturnMethod("simple")).not.toThrow();
});
