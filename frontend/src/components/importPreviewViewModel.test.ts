import { describe, expect, it } from "vitest";
import type { ImportPreview } from "../api/types";
import {
  ignoredSecurity,
  importAsset,
  importPreview,
  importResult,
  refreshPreview,
} from "../test/importPreview";
import { INITIAL_STATE, importReducer } from "./ImportView";
import {
  canChooseAppend,
  canMarkIgnored,
  commitBlockedReason,
  excludeForRequest,
  ignoredLine,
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

describe("Avanza ignore list decisions", () => {
  // Red until the import ignore list lands: excludeForRequest throws not implemented.
  it.fails("exclude includes ignored keys exactly as the export writes them", () => {
    const fundKey = "se0000000002";
    const lockedKey = "LU0000000004";
    const stockKey = "US0000000001";
    const preview = importPreview({
      assets: [
        importAsset(stockKey),
        importAsset(lockedKey, {
          default_selected: false,
          skipped_reason: "Fractional quantity",
          has_proposed_change: false,
        }),
      ],
      ignored: [
        ignoredSecurity("SE0000000002", { asset_keys: [fundKey] }),
        ignoredSecurity("IE0000000003", {
          asset_keys: [],
          default_selected: false,
        }),
      ],
      excluded: [fundKey, lockedKey],
    });
    const selected = ready(preview).selected;

    expect(excludeForRequest(preview, selected).sort()).toEqual([
      lockedKey,
      fundKey,
    ]);
    // Un-ignore can change the selection before the next preview arrives.
    expect(
      excludeForRequest(preview, { ...selected, [fundKey]: true }),
    ).toEqual([lockedKey]);
  });

  // Red until the import ignore list lands: ignoredLine throws not implemented.
  it.fails("ignored line counts every entry and labels its flags", () => {
    const present = ignoredSecurity("SE0000000002", {
      name: "Birch Index Fund",
      rows_after_ignored: 3,
      has_ledger_rows: true,
    });
    const absent = ignoredSecurity("IE0000000003", {
      name: "Cedar ETF",
      ignored_on: "2026-10-11",
      asset_keys: [],
      default_selected: false,
    });

    expect(ignoredLine(importPreview({ ignored: [present, absent] }))).toEqual({
      count: 2,
      entries: [
        {
          isin: present.isin,
          name: present.name,
          ignoredOn: present.ignored_on,
          flags: [
            { label: "3 rows dated after you ignored it", tone: "warning" },
            { label: "has ledger rows", tone: "warning" },
          ],
        },
        {
          isin: absent.isin,
          name: absent.name,
          ignoredOn: absent.ignored_on,
          flags: [{ label: "not in this export", tone: "muted" }],
        },
      ],
    });
  });

  // Red until the import ignore list lands: canMarkIgnored throws not implemented.
  it.fails("mark is offered only when can_ignore", () => {
    expect(
      canMarkIgnored(
        importAsset("US0000000001", {
          is_new_instrument: false,
          can_ignore: true,
        }),
      ),
    ).toBe(true);
    expect(
      canMarkIgnored(
        importAsset("SE0000000002", {
          is_new_instrument: true,
          can_ignore: false,
        }),
      ),
    ).toBe(false);
  });

  // Red until the import ignore list lands: commitBlockedReason returns no reason.
  it.fails("commit is blocked while an ignore change is pending", () => {
    const key = "US0000000001";
    const state = ready(
      importPreview({ assets: [importAsset(key, { can_ignore: true })] }),
    );
    expect(commitBlockedReason(state)).toBeNull();
    expect(
      commitBlockedReason({
        ...state,
        pending: { requestId: 1, kind: "ignore", key },
      }),
    ).toMatch(/\S/);
  });

  // Red until the import ignore list lands: commitBlockedReason returns no reason.
  it.fails("commit is blocked when every security is ignored", () => {
    const ignored = ignoredSecurity("SE0000000002");
    const state = ready(
      importPreview({ ignored: [ignored], excluded: ignored.asset_keys }),
    );

    expect(commitBlockedReason(state)).toMatch(
      /nothing to (write|import|commit)/i,
    );
  });
});
