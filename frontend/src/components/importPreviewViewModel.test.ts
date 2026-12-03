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
  commitReasonDisplay,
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
    const asset = importAsset("sto:example", { name: "Example AB" });
    const other = importAsset("sto:other");
    const preview = refreshPreview({}, { assets: [asset, other] });
    const initial = ready(preview);
    expect(commitBlockedReason(initial)).toBeNull();

    const toggled = importReducer(initial, {
      type: "toggleAsset",
      assetKey: asset.asset_key,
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
      preview: {
        ...preview,
        assets: [{ ...asset, buys: 0, has_proposed_change: false }, other],
        excluded: [asset.asset_key],
      },
    });
    expect(commitBlockedReason(updated)).toBeNull();
    expect(shouldRepreview(updated)).toBe(false);
  });

  it("refresh commit is blocked when every security is ignored", () => {
    const ignored = ignoredSecurity("SE0000000002");
    const state = ready(
      refreshPreview(
        {},
        { assets: [], ignored: [ignored], excluded: ignored.asset_keys },
      ),
    );

    expect(commitBlockedReason(state)).toBe(
      "Nothing to update: the ledger already matches this export.",
    );
  });

  it("refresh commit allows a selected security with only a fill", () => {
    const asset = importAsset("sto:example", {
      name: "Example AB",
      buys: 0,
      already_imported_buys: 1,
      filled: 1,
      has_proposed_change: true,
    });
    const state = ready(
      refreshPreview(
        {
          fills: [
            {
              asset_key: asset.asset_key,
              name: asset.name,
              kind: "BUY",
              quantity: 8,
              trade_date: "2026-05-11",
              fx_rate_to_base: "10.5",
              source_value: null,
              source_currency: null,
              brokerage: null,
              brokerage_currency: null,
            },
          ],
        },
        { assets: [asset] },
      ),
    );

    expect(commitBlockedReason(state)).toBeNull();
  });

  it("refresh commit explains when the only changed security is unticked", () => {
    const changed = importAsset("sto:example");
    const unchanged = importAsset("sto:other", {
      buys: 0,
      has_proposed_change: false,
    });
    const state = ready(
      refreshPreview(
        {},
        { assets: [changed, unchanged], excluded: [changed.asset_key] },
      ),
    );

    expect(commitBlockedReason(state)).toBe(
      "Nothing to update for the selected securities.",
    );
  });

  it("refresh commit explains the ledger already matches when no security has a proposed change", () => {
    const unchanged = importAsset("sto:example", {
      buys: 0,
      already_imported_buys: 1,
      has_proposed_change: false,
    });
    const state = ready(refreshPreview({}, { assets: [unchanged] }));

    expect(commitBlockedReason(state)).toBe(
      "Nothing to update: the ledger already matches this export.",
    );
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
      preview: importPreview({
        replace_candidate_batch_id: 7,
        assets: [importAsset("sto:example", { name: "Example AB" })],
      }),
    });
    expect(commitBlockedReason(append)).toBeNull();
  });

  it("undo only when the result allows rollback", () => {
    expect(showUndo(importResult(true))).toBe(true);
    expect(showUndo(importResult(false))).toBe(false);
  });
});

describe("commit reason display", () => {
  const reason = "The preview needs to be updated.";
  const options = {
    previewLoading: false,
    repreview: false,
    refusal: undefined,
    reasonId: "commit-reason",
    refusalId: "refresh-refusal",
  };

  it("uses the visible reason as the button description", () => {
    expect(commitReasonDisplay(reason, options)).toEqual({
      visibleReason: reason,
      describedById: options.reasonId,
      title: undefined,
    });
  });

  it("uses the visible refusal as the button description", () => {
    const refusal = "A refresh requires an export from one account.";

    expect(commitReasonDisplay(refusal, { ...options, refusal })).toEqual({
      visibleReason: null,
      describedById: options.refusalId,
      title: undefined,
    });
  });

  it.each([
    { status: "updating", repreview: true, previewLoading: false },
    { status: "loading", repreview: false, previewLoading: true },
  ])(
    "keeps the reason in the title while the preview is $status",
    ({ repreview, previewLoading }) => {
      expect(
        commitReasonDisplay(reason, { ...options, repreview, previewLoading }),
      ).toEqual({
        visibleReason: null,
        describedById: undefined,
        title: reason,
      });
    },
  );
});

describe("Avanza ignore list decisions", () => {
  it("exclude includes ignored keys exactly as the export writes them", () => {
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

  it("ignored line counts every entry and labels its flags", () => {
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

  it("mark is offered only when can_ignore", () => {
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

  it("commit is blocked while an ignore change is pending", () => {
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

  it("commit is blocked when every security is ignored", () => {
    const ignored = ignoredSecurity("SE0000000002");
    const state = ready(
      importPreview({ ignored: [ignored], excluded: ignored.asset_keys }),
    );

    expect(commitBlockedReason(state)).toMatch(
      /nothing to (write|import|commit)/i,
    );
  });
});
