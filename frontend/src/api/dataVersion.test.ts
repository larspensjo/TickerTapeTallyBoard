import { describe, expect, it } from "vitest";
import {
  type DataVersion,
  isOlderRevision,
  type RefreshProgress,
  selectRefreshing,
  selectRefreshProgress,
  selectSnapshot,
  selectValuationDate,
  versionToken,
} from "./dataVersion";

const version: DataVersion = {
  data_revision: "ledger-a:7",
  valuation_date: "2026-09-12",
  prices_refreshing: false,
  refresh_progress: null,
};

it("orders revisions by number, within one ledger only", () => {
  expect(isOlderRevision("a:9", "a:10")).toBe(true);
  expect(isOlderRevision("a:10", "a:10")).toBe(false);
  expect(isOlderRevision("a:10", "a:9")).toBe(false);
  expect(isOlderRevision("a:9", "b:10")).toBe(false);
});

it("selectors pick only their fields", () => {
  const progress: RefreshProgress = {
    stage: "step",
    steps: [{ id: "prices", label: "Prices" }],
    step_index: 0,
    part: null,
    done: 12,
    total: 40,
    prices_published: false,
  };
  const refreshing: DataVersion = {
    ...version,
    prices_refreshing: true,
    refresh_progress: progress,
  };
  const progressOnly: DataVersion = {
    ...refreshing,
    refresh_progress: { ...progress, done: 13 },
  };

  expect(selectSnapshot(refreshing)).toEqual({
    token: "ledger-a:7@2026-09-12",
    revision: "ledger-a:7",
  });
  expect(selectSnapshot(progressOnly)).toEqual(selectSnapshot(refreshing));
  expect(selectValuationDate(refreshing)).toBe("2026-09-12");
  expect(selectRefreshing(refreshing)).toBe(true);
  expect(selectRefreshProgress(refreshing)).toEqual(
    refreshing.refresh_progress,
  );
  expect(selectRefreshProgress(version)).toBeNull();
});

describe("versionToken", () => {
  it("combines the revision and the server's date", () => {
    expect(versionToken(version)).toBe("ledger-a:7@2026-09-12");
  });

  it("changes when either part changes", () => {
    expect(versionToken({ ...version, data_revision: "ledger-a:8" })).not.toBe(
      versionToken(version),
    );
    expect(versionToken({ ...version, valuation_date: "2026-09-13" })).not.toBe(
      versionToken(version),
    );
  });
});
