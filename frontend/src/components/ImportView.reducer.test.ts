import { describe, expect, it } from "vitest";
import type { ConvictionClosePosition, ImportPreview } from "../api/types";
import {
  ignoredSecurity,
  importAsset,
  importPreview,
  importResult,
  refreshPreview,
} from "../test/importPreview";
import { INITIAL_STATE, importReducer } from "./ImportView";
import {
  activeConvictionClosePositions,
  allConvictionChoicesMade,
  allSelectableSelected,
  convictionCommitParams,
  selectedFromPreview,
  shouldRepreview,
} from "./importPreviewViewModel";

function makePreview(
  assets: Array<{
    asset_key: string;
    default_selected: boolean;
    skipped_reason: string | null;
  }> = [],
  convictionClosePositions: ConvictionClosePosition[] = [],
): ImportPreview {
  return importPreview({
    assets: assets.map((asset) => importAsset(asset.asset_key, asset)),
    excluded: assets
      .filter((asset) => !asset.default_selected)
      .map((asset) => asset.asset_key),
    conviction_close_positions: convictionClosePositions,
  });
}

function closePosition(assetKey: string): ConvictionClosePosition {
  return {
    instrument_id: 1,
    asset_key: assetKey,
    symbol: assetKey.toUpperCase(),
    conviction: "High",
  };
}

const ASSET_A = {
  asset_key: "AAPL",
  default_selected: true,
  skipped_reason: null,
};
const ASSET_B = {
  asset_key: "TSLA",
  default_selected: false,
  skipped_reason: null,
};
const ASSET_SKIP = {
  asset_key: "SKIP",
  default_selected: false,
  skipped_reason: "no_mapping",
};

describe("selectedFromPreview", () => {
  it("maps each asset key to its default_selected value", () => {
    const preview = makePreview([ASSET_A, ASSET_B, ASSET_SKIP]);
    expect(selectedFromPreview(preview, "sharesight")).toEqual({
      AAPL: true,
      TSLA: false,
      SKIP: false,
    });
  });

  it("returns empty record for empty assets", () => {
    expect(selectedFromPreview(makePreview(), "avanza")).toEqual({});
  });
});

describe("importReducer", () => {
  it("resets to idle and clears fields on sourceSelected", () => {
    const withPreview = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A]),
      fileName: "trades.csv",
    });
    const next = importReducer(
      { ...withPreview, removalConfirmed: true },
      { type: "sourceSelected", source: "sharesight" },
    );
    expect(next.phase).toBe("idle");
    expect(next.source).toBe("sharesight");
    expect(next.fileName).toBeNull();
    expect(next.preview).toBeNull();
    expect(next.result).toBeNull();
    expect(next.error).toBeNull();
    expect(next.selected).toEqual({});
    expect(next.confirmingDuplicate).toBe(false);
    expect(next.removalConfirmed).toBe(false);
  });

  it("moves to previewing on fileSelected", () => {
    const next = importReducer(INITIAL_STATE, {
      type: "fileSelected",
      fileName: "trades.csv",
    });
    expect(next.phase).toBe("previewing");
    expect(next.fileName).toBe("trades.csv");
    expect(next.preview).toBeNull();
    expect(next.result).toBeNull();
    expect(next.error).toBeNull();
    expect(next.selected).toEqual({});
  });

  it("previewReady seeds the selection from the excluded echo", () => {
    const preview = {
      ...makePreview([ASSET_A, ASSET_B, ASSET_SKIP]),
      excluded: [ASSET_A.asset_key, ASSET_SKIP.asset_key],
    };
    const next = importReducer(
      { ...INITIAL_STATE, removalConfirmed: true },
      { type: "previewReady", preview, fileName: "trades.csv" },
    );
    expect(next.phase).toBe("previewReady");
    expect(next.fileName).toBe("trades.csv");
    expect(next.preview).toBe(preview);
    expect(next.selected).toEqual({ AAPL: false, TSLA: true, SKIP: false });
    expect(next.result).toBeNull();
    expect(next.error).toBeNull();
    expect(next.confirmingDuplicate).toBe(false);
    expect(next.removalConfirmed).toBe(false);
  });

  it("toggling an asset clears the tick and marks the preview stale", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A]),
      fileName: "trades.csv",
    });
    const confirmed = importReducer(ready, {
      type: "toggleRemovalConfirmation",
    });
    expect(confirmed.removalConfirmed).toBe(true);

    const toggled = importReducer(confirmed, {
      type: "toggleAsset",
      assetKey: ASSET_A.asset_key,
    });
    expect(toggled.removalConfirmed).toBe(false);
    expect(toggled.previewStatus).toBe("stale");

    const cleared = importReducer(confirmed, {
      type: "setAllAssets",
      selected: false,
    });
    expect(cleared.removalConfirmed).toBe(false);
    expect(cleared.previewStatus).toBe("stale");
  });

  it("previewRefreshed keeps the selection", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A, ASSET_B]),
      fileName: "trades.csv",
    });
    const changed = importReducer(ready, {
      type: "toggleAsset",
      assetKey: ASSET_A.asset_key,
    });
    const confirmed = importReducer(changed, {
      type: "toggleRemovalConfirmation",
    });
    const updated = {
      ...makePreview([ASSET_A, ASSET_B]),
      excluded: [ASSET_A.asset_key, ASSET_B.asset_key],
    };
    const next = importReducer(confirmed, {
      type: "previewRefreshed",
      preview: updated,
    });
    expect(next.preview).toBe(updated);
    expect(next.selected).toEqual({ AAPL: false, TSLA: false });
    expect(next.removalConfirmed).toBe(false);
    expect(next.previewStatus).toBe("current");
  });

  it("previewRefreshed keeps conviction choices for positions still closing", () => {
    const kept = closePosition("sto:keep");
    const cleared = closePosition("sto:clear");
    const noLongerClosing = closePosition("sto:no-longer-closing");
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: refreshPreview(
        {},
        { conviction_close_positions: [kept, cleared, noLongerClosing] },
      ),
      fileName: "trades.csv",
    });
    const next = importReducer(
      {
        ...ready,
        convictionChoices: {
          [kept.asset_key]: "keep",
          [cleared.asset_key]: "other",
          [noLongerClosing.asset_key]: "keep",
        },
      },
      {
        type: "previewRefreshed",
        preview: refreshPreview(
          {},
          {
            conviction_close_positions: [
              kept,
              cleared,
              closePosition("sto:new-close"),
            ],
          },
        ),
      },
    );

    expect(next.convictionChoices).toEqual({
      [kept.asset_key]: "keep",
      [cleared.asset_key]: "other",
    });
  });

  it("a refused refresh commit marks the preview stale and clears the tick", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: refreshPreview({
        change_token: "expired-token",
        requires_removal_tick: true,
      }),
      fileName: "trades.csv",
    });
    const confirmed = importReducer(ready, {
      type: "toggleRemovalConfirmation",
    });
    const committing = importReducer(confirmed, { type: "commitStarted" });

    for (const code of [
      "refresh_changes_changed",
      "refresh_changes_unconfirmed",
    ]) {
      const next = importReducer(committing, {
        type: "failed",
        code,
        message: "Preview the export again.",
      });

      expect(next.previewStatus).toBe("stale");
      expect(next.removalConfirmed).toBe(false);
      expect(shouldRepreview(next)).toBe(true);
      expect(next.error).toBe("Preview the export again.");
    }
  });

  it("append mode switch marks the preview stale", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: refreshPreview(),
      fileName: "trades.csv",
    });
    const appending = importReducer(ready, { type: "confirmAppend" });
    expect(appending.mode).toBe("append");
    expect(appending.previewStatus).toBe("stale");

    const appendReady = importReducer(appending, {
      type: "previewRefreshed",
      preview: importPreview({ replace_candidate_batch_id: 7 }),
    });
    const back = importReducer(appendReady, { type: "cancelAppend" });
    expect(back.mode).toBe("refresh");
    expect(back.previewStatus).toBe("stale");
  });

  it("sets confirmingDuplicate on confirmDuplicate and clears error", () => {
    const withError = { ...INITIAL_STATE, error: "old" };
    const next = importReducer(withError, { type: "confirmDuplicate" });
    expect(next.confirmingDuplicate).toBe(true);
    expect(next.error).toBeNull();
  });

  it("clears confirmingDuplicate on cancelDuplicate and clears error", () => {
    const confirming = {
      ...INITIAL_STATE,
      confirmingDuplicate: true,
      error: "old",
    };
    const next = importReducer(confirming, { type: "cancelDuplicate" });
    expect(next.confirmingDuplicate).toBe(false);
    expect(next.error).toBeNull();
  });

  it("toggles a selectable asset", () => {
    const preview = makePreview([ASSET_A]);
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview,
      fileName: "trades.csv",
    });
    expect(ready.selected.AAPL).toBe(true);

    const toggled = importReducer(ready, {
      type: "toggleAsset",
      assetKey: "AAPL",
    });
    expect(toggled.selected.AAPL).toBe(false);

    const toggledBack = importReducer(toggled, {
      type: "toggleAsset",
      assetKey: "AAPL",
    });
    expect(toggledBack.selected.AAPL).toBe(true);
  });

  it("ignores toggling an unknown asset", () => {
    const preview = makePreview([ASSET_A]);
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview,
      fileName: "trades.csv",
    });
    const same = importReducer(ready, {
      type: "toggleAsset",
      assetKey: "does-not-exist",
    });
    expect(same).toEqual(ready);
  });

  it("ignores toggling an asset with a skipped_reason", () => {
    const preview = makePreview([ASSET_SKIP]);
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview,
      fileName: "trades.csv",
    });
    const same = importReducer(ready, {
      type: "toggleAsset",
      assetKey: "SKIP",
    });
    expect(same).toEqual(ready);
  });

  it("returns state unchanged if toggleAsset is called with no preview", () => {
    const same = importReducer(INITIAL_STATE, {
      type: "toggleAsset",
      assetKey: "AAPL",
    });
    expect(same).toBe(INITIAL_STATE);
  });

  it("selects all selectable assets on setAllAssets(true), leaving locked rows untouched", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A, ASSET_B, ASSET_SKIP]),
      fileName: "trades.csv",
    });
    const next = importReducer(ready, {
      type: "setAllAssets",
      selected: true,
    });
    expect(next.selected).toEqual({ AAPL: true, TSLA: true, SKIP: false });
  });

  it("clears all selectable assets on setAllAssets(false), leaving locked rows untouched", () => {
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A, ASSET_B, ASSET_SKIP]),
      fileName: "trades.csv",
    });
    const next = importReducer(ready, {
      type: "setAllAssets",
      selected: false,
    });
    expect(next.selected).toEqual({ AAPL: false, TSLA: false, SKIP: false });
  });

  it("returns state unchanged if setAllAssets is called with no preview", () => {
    const same = importReducer(INITIAL_STATE, {
      type: "setAllAssets",
      selected: true,
    });
    expect(same).toBe(INITIAL_STATE);
  });

  it("moves to committing on commitStarted", () => {
    const next = importReducer(INITIAL_STATE, { type: "commitStarted" });
    expect(next.phase).toBe("committing");
    expect(next.error).toBeNull();
  });

  it("a busy refusal keeps the preview so the commit can be retried", () => {
    const included = "US0000000001";
    const excluded = "US0000000002";
    const preview = importPreview({
      assets: [
        importAsset(included),
        importAsset(excluded, { default_selected: false }),
      ],
      excluded: [excluded],
    });
    const ready = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview,
      fileName: "synthetic-trades.csv",
    });
    const committing = importReducer(ready, { type: "commitStarted" });
    const message =
      "ledger_busy: Another change to the ledger is still being saved. Try again in a moment.";
    const next = importReducer(committing, {
      type: "failed",
      code: "ledger_busy",
      message,
    });

    expect(
      [next.preview, next.selected, next.previewStatus, next.error],
      "a busy refusal keeps the preview so the commit can be retried",
    ).toEqual([
      preview,
      { [included]: true, [excluded]: false },
      "current",
      message,
    ]);
  });

  it("stores result and moves to committed on committed", () => {
    const result = importResult(true);
    const next = importReducer(INITIAL_STATE, { type: "committed", result });
    expect(next.phase).toBe("committed");
    expect(next.result).toBe(result);
    expect(next.preview).toBeNull();
    expect(next.error).toBeNull();
    expect(next.selected).toEqual({});
    expect(next.confirmingDuplicate).toBe(false);
  });

  it("moves to error phase on failed", () => {
    const next = importReducer(INITIAL_STATE, {
      type: "failed",
      message: "something went wrong",
    });
    expect(next.phase).toBe("error");
    expect(next.error).toBe("something went wrong");
    expect(next.confirmingDuplicate).toBe(false);
  });

  it("returns to INITIAL_STATE on reset", () => {
    const withPreview = importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview: makePreview([ASSET_A]),
      fileName: "trades.csv",
    });
    const reset = importReducer(
      { ...withPreview, removalConfirmed: true },
      { type: "reset" },
    );
    expect(reset).toEqual(INITIAL_STATE);
  });
});

describe("Avanza ignore list reducer", () => {
  const stockKey = "US0000000001";
  const fundKey = "se0000000002";
  const lockedKey = "LU0000000004";
  const fileName = "synthetic-trades.csv";

  function ready(preview: ImportPreview) {
    return importReducer(INITIAL_STATE, {
      type: "previewReady",
      preview,
      fileName,
    });
  }

  it("previewReady seeds every ignored asset key as unticked", () => {
    // Keep ignored keys out of the echo here to exercise seeding from ignored[].
    const state = ready(
      importPreview({
        assets: [
          importAsset(stockKey),
          importAsset(lockedKey, {
            default_selected: false,
            skipped_reason: "Fractional quantity",
            has_proposed_change: false,
          }),
        ],
        excluded: [lockedKey],
        ignored: [
          ignoredSecurity("SE0000000002", {
            asset_keys: [fundKey, "SE0000000002"],
          }),
          ignoredSecurity("IE0000000003", {
            asset_keys: [],
            default_selected: false,
          }),
        ],
      }),
    );

    expect(state.selected).toEqual({
      [stockKey]: true,
      [lockedKey]: false,
      [fundKey]: false,
      SE0000000002: false,
    });
  });

  it("select all leaves ignored securities unticked", () => {
    const state = ready(
      importPreview({
        assets: [importAsset(stockKey)],
        excluded: [stockKey],
        ignored: [ignoredSecurity("SE0000000002", { asset_keys: [fundKey] })],
      }),
    );
    const next = importReducer(state, { type: "setAllAssets", selected: true });

    expect(next.selected).toEqual({ [stockKey]: true, [fundKey]: false });
  });

  it("ignoreSaved unticks the security and marks the preview stale", () => {
    const state = ready(
      refreshPreview(
        {},
        { assets: [importAsset(stockKey, { can_ignore: true })] },
      ),
    );
    const confirmed = importReducer(state, {
      type: "toggleRemovalConfirmation",
    });
    const pending = importReducer(confirmed, {
      type: "ignoreRequested",
      requestId: 1,
      assetKey: stockKey,
    });
    const next = importReducer(pending, { type: "ignoreSaved", requestId: 1 });

    expect(next.selected[stockKey]).toBe(false);
    expect(next.previewStatus).toBe("stale");
    expect(next.removalConfirmed).toBe(false);
    expect(next.pending).toBeNull();
    expect(shouldRepreview(next)).toBe(true);
  });

  it("unignoreSaved restores ordinary eligibility", () => {
    const writable = ignoredSecurity("SE0000000002", { asset_keys: [fundKey] });
    const locked = ignoredSecurity(lockedKey, {
      default_selected: false,
      skipped_reason: "Fractional quantity",
    });
    const state = ready(
      importPreview({
        ignored: [writable, locked],
        excluded: [fundKey, lockedKey],
      }),
    );

    for (const [requestId, entry, selected] of [
      [1, writable, { [fundKey]: true, [lockedKey]: false }],
      [2, locked, { [fundKey]: false, [lockedKey]: false }],
    ] as const) {
      const pending = importReducer(state, {
        type: "unignoreRequested",
        requestId,
        isin: entry.isin,
      });
      const next = importReducer(pending, { type: "unignoreSaved", requestId });

      expect(next.selected).toEqual(selected);
      expect(next.previewStatus).toBe("stale");
      expect(next.pending).toBeNull();
      expect(shouldRepreview(next)).toBe(true);
    }
  });

  it("a second ignore request while one is pending is refused", () => {
    const state = ready(
      importPreview({
        assets: [
          importAsset(stockKey, { can_ignore: true }),
          importAsset(fundKey, { can_ignore: true }),
        ],
      }),
    );
    const pending = importReducer(state, {
      type: "ignoreRequested",
      requestId: 1,
      assetKey: stockKey,
    });
    expect(pending.pending).toEqual({
      requestId: 1,
      kind: "ignore",
      key: stockKey,
    });

    expect(
      importReducer(pending, {
        type: "ignoreRequested",
        requestId: 2,
        assetKey: fundKey,
      }),
    ).toEqual(pending);
  });

  it("a late completion after a file change is dropped", () => {
    const preview = importPreview({
      assets: [importAsset(stockKey, { can_ignore: true })],
    });
    const pending = importReducer(ready(preview), {
      type: "ignoreRequested",
      requestId: 1,
      assetKey: stockKey,
    });
    expect(pending.pending?.requestId).toBe(1);

    // A file pick is blocked while pending. Reset abandons the old request.
    const nextFile = {
      type: "fileSelected",
      fileName: "next-synthetic-trades.csv",
    } as const;
    expect(importReducer(pending, nextFile)).toEqual(pending);
    const reset = importReducer(pending, { type: "reset" });
    const picked = importReducer(reset, nextFile);
    const next = importReducer(picked, {
      type: "previewReady",
      preview,
      fileName: nextFile.fileName,
    });
    expect(next.pending).toBeNull();

    const requestedAgain = importReducer(next, {
      type: "ignoreRequested",
      requestId: 2,
      assetKey: stockKey,
    });
    expect(requestedAgain.pending?.requestId).toBe(2);
    const completed = importReducer(requestedAgain, {
      type: "ignoreSaved",
      requestId: 1,
    });
    expect(completed).toEqual(requestedAgain);
    expect(completed.selected[stockKey]).toBe(true);
  });

  it("a completion for another request is dropped", () => {
    const ignored = ignoredSecurity("SE0000000002", { asset_keys: [fundKey] });
    const state = ready(
      importPreview({ ignored: [ignored], excluded: [fundKey] }),
    );
    const pending = importReducer(state, {
      type: "unignoreRequested",
      requestId: 1,
      isin: ignored.isin,
    });
    expect(pending.pending).toEqual({
      requestId: 1,
      kind: "unignore",
      key: ignored.isin,
    });

    expect(
      importReducer(pending, { type: "unignoreSaved", requestId: 2 }),
    ).toEqual(pending);
  });

  it("ignoreFailed keeps the preview and shows the message", () => {
    const preview = importPreview({
      assets: [importAsset(stockKey, { can_ignore: true })],
    });
    const state = ready(preview);
    const pending = importReducer(state, {
      type: "ignoreRequested",
      requestId: 1,
      assetKey: stockKey,
    });
    const message = "This security has ledger transactions.";
    const next = importReducer(pending, {
      type: "ignoreFailed",
      requestId: 1,
      message,
    });

    expect(next.preview).toBe(preview);
    expect(next.selected).toEqual(state.selected);
    expect(next.error).toBe(message);
    expect(next.pending).toBeNull();
  });
});

describe("allSelectableSelected", () => {
  it("is true only when every selectable asset is selected", () => {
    const preview = makePreview([ASSET_A, ASSET_B, ASSET_SKIP]);
    expect(
      allSelectableSelected(preview, { AAPL: true, TSLA: true, SKIP: false }),
    ).toBe(true);
    expect(
      allSelectableSelected(preview, { AAPL: true, TSLA: false, SKIP: false }),
    ).toBe(false);
  });

  it("ignores locked assets when deciding", () => {
    const preview = makePreview([ASSET_A, ASSET_SKIP]);
    expect(allSelectableSelected(preview, { AAPL: true, SKIP: false })).toBe(
      true,
    );
  });

  it("is false when there are no selectable assets", () => {
    expect(allSelectableSelected(makePreview([ASSET_SKIP]), {})).toBe(false);
    expect(allSelectableSelected(makePreview(), {})).toBe(false);
  });
});

describe("conviction close-position choices", () => {
  it("records a keep/clear choice per asset key", () => {
    const next = importReducer(INITIAL_STATE, {
      type: "setConvictionChoice",
      assetKey: "nasdaq:msft",
      choice: "other",
    });
    expect(next.convictionChoices).toEqual({ "nasdaq:msft": "other" });
  });

  it("clears staged choices when a new preview arrives", () => {
    const withChoice = importReducer(INITIAL_STATE, {
      type: "setConvictionChoice",
      assetKey: "nasdaq:msft",
      choice: "keep",
    });
    const next = importReducer(withChoice, {
      type: "previewReady",
      preview: makePreview(),
      fileName: "trades.csv",
    });
    expect(next.convictionChoices).toEqual({});
  });

  it("blocks commit until every closing position has a choice", () => {
    const preview = makePreview(
      [],
      [closePosition("nasdaq:msft"), closePosition("sto:nord")],
    );
    const positions = activeConvictionClosePositions(preview, {});
    expect(allConvictionChoicesMade(positions, {})).toBe(false);
    expect(allConvictionChoicesMade(positions, { "nasdaq:msft": "keep" })).toBe(
      false,
    );
    expect(
      allConvictionChoicesMade(positions, {
        "nasdaq:msft": "keep",
        "sto:nord": "other",
      }),
    ).toBe(true);
  });

  it("does not block commit when nothing is closing", () => {
    expect(
      allConvictionChoicesMade(
        activeConvictionClosePositions(makePreview(), {}),
        {},
      ),
    ).toBe(true);
    expect(
      allConvictionChoicesMade(activeConvictionClosePositions(null, {}), {}),
    ).toBe(true);
  });

  it("does not block commit for a closing asset the user deselected", () => {
    const preview = makePreview(
      [{ asset_key: "AAPL", default_selected: true, skipped_reason: null }],
      [closePosition("AAPL")],
    );
    // Selected: the closing position is active and must be decided.
    const whenSelected = activeConvictionClosePositions(preview, {
      AAPL: true,
    });
    expect(allConvictionChoicesMade(whenSelected, {})).toBe(false);
    // Deselected: it is excluded from the commit, so no choice is required and
    // nothing is serialized for it.
    const whenDeselected = activeConvictionClosePositions(preview, {
      AAPL: false,
    });
    expect(allConvictionChoicesMade(whenDeselected, {})).toBe(true);
    expect(convictionCommitParams(whenDeselected, {})).toEqual({
      keep: [],
      toOther: [],
    });
  });

  it("serializes choices into keep and change-to-other lists", () => {
    const preview = makePreview(
      [],
      [closePosition("nasdaq:msft"), closePosition("sto:nord")],
    );
    const params = convictionCommitParams(
      activeConvictionClosePositions(preview, {}),
      {
        "nasdaq:msft": "keep",
        "sto:nord": "other",
      },
    );
    expect(params.keep).toEqual(["nasdaq:msft"]);
    expect(params.toOther).toEqual(["sto:nord"]);
  });
});
