import { describe, expect, it } from "vitest";
import type { ImportPreview } from "../api/types";
import {
  importPreview,
  importResult,
  refreshPreview,
} from "../test/importPreview";
import { INITIAL_STATE, importReducer } from "./ImportView";
import {
  canChooseAppend,
  commitBlockedReason,
  shouldRepreview,
  showUndo,
} from "./importPreviewViewModel";

function ready(preview: ImportPreview) {
  return importReducer(INITIAL_STATE, {
    type: "previewReady",
    preview,
    fileName: "trades.csv",
  });
}

describe("Avanza preview decisions", () => {
  it("commit is blocked when the selection differs from the preview's excluded set", () => {
    const preview = refreshPreview();
    const initial = ready(preview);
    expect(commitBlockedReason(initial)).toBeNull();

    const toggled = importReducer(initial, {
      type: "toggleAsset",
      assetKey: "sto:example",
    });
    // Even a ready response is stale if it covers the wrong selection.
    const mismatched = importReducer(toggled, {
      type: "previewRefreshed",
      preview,
    });
    expect(commitBlockedReason(mismatched)).toBe(
      "The preview needs to be updated.",
    );
    expect(shouldRepreview(mismatched)).toBe(true);

    const updated = importReducer(toggled, {
      type: "previewRefreshed",
      preview: { ...preview, excluded: ["sto:example"] },
    });
    expect(commitBlockedReason(updated)).toBeNull();
    expect(shouldRepreview(updated)).toBe(false);
  });

  it("commit is blocked until removals are ticked", () => {
    const required = ready(refreshPreview({ requires_removal_tick: true }));
    expect(commitBlockedReason(required)).toBe(
      "Confirm the removals to update this import.",
    );
    const confirmed = importReducer(required, {
      type: "toggleRemovalConfirmation",
    });
    expect(commitBlockedReason(confirmed)).toBeNull();
    expect(commitBlockedReason(ready(refreshPreview()))).toBeNull();
  });

  it("commit is blocked while the preview is stale or loading", () => {
    const initial = ready(refreshPreview());
    expect(commitBlockedReason({ ...initial, previewStatus: "stale" })).toBe(
      "The preview needs to be updated.",
    );
    expect(commitBlockedReason(initial, true)).toBe(
      "The preview needs to be updated.",
    );
    expect(commitBlockedReason(initial)).toBeNull();
  });

  it("refresh refusal blocks only the refresh action", () => {
    const message = "A refresh requires an export from one account.";
    const refusal = { code: "refresh_account_unclear", message };
    const initial = ready(refreshPreview({ refusal }));
    expect(commitBlockedReason(initial)).toBe(message);
    expect(canChooseAppend(initial)).toBe(true);

    const switching = importReducer(initial, { type: "confirmAppend" });
    expect(commitBlockedReason(switching)).toBe(
      "The preview needs to be updated.",
    );
    const append = importReducer(switching, {
      type: "previewRefreshed",
      preview: importPreview({ replace_candidate_batch_id: 7 }),
    });
    expect(commitBlockedReason(append)).toBeNull();
  });

  it("undo only when the result allows rollback", () => {
    expect(showUndo(importResult(true))).toBe(true);
    expect(showUndo(importResult(false))).toBe(false);
  });
});
