import type { ConvictionChange } from "../api/queries";
import type {
  AvailabilityValue,
  Conviction,
  ConvictionTarget,
  Holding,
  TargetStatus,
} from "../api/types";
import {
  formatGroupedNumber,
  parseFiniteNumber,
  unavailableValue,
} from "./valuationDisplay";

/** Selectable conviction levels, ordered from lowest to highest weight. */
export const CONVICTION_OPTIONS: Conviction[] = [
  "Other",
  "Low",
  "Medium",
  "High",
];

/** Display label for a conviction level (already human-readable, kept as a
 * single source of truth for the UI and search text). */
export function convictionLabel(conviction: Conviction): string {
  return conviction;
}

const TARGET_STATUS_LABELS: Record<TargetStatus, string> = {
  below: "Below",
  on_target: "On target",
  above: "Above",
  no_target: "No target",
  excluded_unavailable: "Excluded",
  unavailable: "Unavailable",
};

export function targetStatusLabel(status: TargetStatus): string {
  return TARGET_STATUS_LABELS[status];
}

const TARGET_STATUS_ORDER: TargetStatus[] = [
  "below",
  "on_target",
  "above",
  "no_target",
  "excluded_unavailable",
  "unavailable",
];

export function targetStatusRank(status: TargetStatus): number {
  return TARGET_STATUS_ORDER.indexOf(status);
}

/**
 * A target status is a data-quality alert only when the value could not be
 * computed. Below/on-target/above are normal informative states and use the
 * neutral chip; excluded/unavailable use the warning chip.
 */
export function isTargetAlert(status: TargetStatus): boolean {
  return status === "excluded_unavailable" || status === "unavailable";
}

/**
 * Target gaps follow plain sign colouring (`signedTone`): a positive gap means
 * the holding is above target because it appreciated more than its peers and
 * reads as `up`/green; a negative gap reads as `down`/red. This matches P&L
 * colouring (decision log 2026-07-07, reversing the earlier inverted scheme).
 */

/** Full half-bar (and clamp point) of the target gap bar, in gap percent. */
export const TARGET_GAP_BAR_CLAMP_PERCENT = 50;

/**
 * View model for the diverging target gap bar. `widthPercent` is the fill
 * width as a percentage of the full track (0..50): the gap percent clamped to
 * `TARGET_GAP_BAR_CLAMP_PERCENT`, mapped onto one half of the track.
 */
export interface TargetGapBar {
  side: "above" | "below" | "on_target";
  widthPercent: number;
  tooltip: string;
}

export interface GapBarGeometry {
  side: "above" | "below" | "on_target";
  widthPercent: number;
}

/**
 * Geometry of the diverging gap bar for a signed gap percent: side by sign,
 * width clamped to TARGET_GAP_BAR_CLAMP_PERCENT and mapped onto one half of
 * the track (0..50). Shared by Holdings targets and the rebalance balance.
 */
export function gapBarGeometry(gapPercent: number): GapBarGeometry {
  const magnitude = Math.min(
    Math.abs(gapPercent),
    TARGET_GAP_BAR_CLAMP_PERCENT,
  );
  const widthPercent = (magnitude / TARGET_GAP_BAR_CLAMP_PERCENT) * 50;
  const side =
    gapPercent === 0 ? "on_target" : gapPercent > 0 ? "above" : "below";

  return { side, widthPercent };
}

/**
 * Bar for a holding's target gap, or null when no gap can be computed
 * (no target, excluded, or valuation unavailable) — those rows render an
 * empty cell by design.
 */
export function targetGapBar(target: ConvictionTarget): TargetGapBar | null {
  if (
    target.target_gap_percent.status !== "available" ||
    target.target_value_base.status !== "available" ||
    target.target_gap_base.status !== "available"
  ) {
    return null;
  }

  const gapPercent = parseFiniteNumber(target.target_gap_percent.value);
  if (gapPercent === null) {
    return null;
  }

  const geometry = gapBarGeometry(gapPercent);

  const tooltip = [
    `Target SEK ${formatGroupedNumber(target.target_value_base.value)}`,
    `Gap SEK ${formatGroupedNumber(target.target_gap_base.value)} (${formatGroupedNumber(target.target_gap_percent.value)}%)`,
    targetStatusLabel(target.status),
  ].join("\n");

  return { ...geometry, tooltip };
}

/** The conviction a holding currently shows, honouring any staged (unsaved)
 * edit over the saved value. */
export function effectiveConviction(
  holding: Holding,
  edits: ConvictionEdits,
): Conviction {
  return edits[holding.instrument.id] ?? holding.instrument.conviction;
}

/** Extra searchable text for a holding: its saved conviction and target
 * status, so the Holdings filter matches on them. */
export function holdingConvictionSearchText(holding: Holding): string {
  return [
    convictionLabel(holding.instrument.conviction),
    targetStatusLabel(holding.conviction_target.status),
  ].join(" ");
}

/**
 * Value sort key for the Holdings table. Watchlist rows display a blank value
 * but should cluster with zero when sorted by Value.
 */
export function holdingValueSortField(
  holding: Holding,
): AvailabilityValue<string> {
  if (holding.row_kind === "watchlist") {
    return { status: "available", value: "0.00" };
  }

  return (
    holding.valuation?.market_value_base ??
    unavailableValue("valuation_unavailable")
  );
}

/**
 * Hint text shown when watchlist rows are hidden but still participate in the
 * shared target pool.
 */
export function watchlistTargetsHint(
  hiddenWatchlistPoolCount: number,
): string | null {
  if (hiddenWatchlistPoolCount <= 0) {
    return null;
  }

  return `Targets include ${formatGroupedNumber(hiddenWatchlistPoolCount)} watchlist instruments`;
}

/** Signed gap percent used for the "Target gap" sort column, so the order
 * runs most-below -> most-above (rows without a gap sort as unavailable). */
export function targetGapPercentField(target: ConvictionTarget) {
  return target.target_gap_percent;
}

/**
 * Staged, not-yet-saved conviction edits keyed by instrument id. A key is
 * present only when the staged value differs from the saved value, so the map
 * being non-empty is exactly "there are unsaved changes".
 */
export type ConvictionEdits = Record<number, Conviction>;

/**
 * Staged edits plus the values a save has just written. Until the refreshed
 * holdings arrive the shown data still carries the old values, so the written
 * ones stand in for them; `shownRevision` names the data they replace.
 */
export interface ConvictionEditState {
  edits: ConvictionEdits;
  justSaved: { shownRevision: string | null; values: ConvictionEdits } | null;
}

export const initialConvictionEditState: ConvictionEditState = {
  edits: {},
  justSaved: null,
};

export type ConvictionEditAction =
  | {
      type: "stage";
      instrumentId: number;
      saved: Conviction;
      conviction: Conviction;
    }
  | { type: "discard" }
  | {
      type: "saved";
      changes: ConvictionChange[];
      shownRevision: string | null;
    }
  | { type: "holdingsReceived"; revision: string; holdings: Holding[] };

export function convictionEditsReducer(
  state: ConvictionEditState,
  action: ConvictionEditAction,
): ConvictionEditState {
  switch (action.type) {
    case "stage": {
      const edits = { ...state.edits };
      if (action.conviction === action.saved) {
        // Selecting the saved value again clears the pending change.
        delete edits[action.instrumentId];
      } else {
        edits[action.instrumentId] = action.conviction;
      }
      return { ...state, edits };
    }
    case "discard":
      return { ...state, edits: {} };
    case "saved": {
      const edits = { ...state.edits };
      const values = { ...state.justSaved?.values };
      for (const { instrument_id, conviction } of action.changes) {
        delete edits[instrument_id];
        values[instrument_id] = conviction;
      }
      return {
        edits,
        justSaved: { shownRevision: action.shownRevision, values },
      };
    }
    case "holdingsReceived": {
      const justSaved =
        state.justSaved?.shownRevision === action.revision
          ? state.justSaved
          : null;
      // An edit the data has caught up with is done. Left in place it would
      // come back, and overwrite newer data, if the value changed again.
      const pending = pendingConvictionChanges(
        state.edits,
        withSavedConvictions(action.holdings, justSaved),
      );
      if (
        justSaved === state.justSaved &&
        pending.length === Object.keys(state.edits).length
      ) {
        return state;
      }
      return {
        edits: Object.fromEntries(
          pending.map((change) => [change.instrument_id, change.conviction]),
        ),
        justSaved,
      };
    }
  }
}

/** Holdings with the values a save has just written in place of older ones. */
export function withSavedConvictions(
  holdings: Holding[],
  justSaved: ConvictionEditState["justSaved"],
): Holding[] {
  if (justSaved === null) {
    return holdings;
  }

  return holdings.map((holding) => {
    const conviction = justSaved.values[holding.instrument.id];
    return conviction === undefined ||
      conviction === holding.instrument.conviction
      ? holding
      : { ...holding, instrument: { ...holding.instrument, conviction } };
  });
}

export function hasConvictionEdits(edits: ConvictionEdits): boolean {
  return Object.keys(edits).length > 0;
}

export function convictionEditsToChanges(
  edits: ConvictionEdits,
): ConvictionChange[] {
  return Object.entries(edits).map(([instrumentId, conviction]) => ({
    instrument_id: Number(instrumentId),
    conviction,
  }));
}

/**
 * Staged changes that still differ from the currently saved conviction. A
 * background refetch can move a holding's saved value to match a staged edit;
 * such edits are no-ops and are dropped so Save is not enabled for a write
 * that would change nothing.
 */
export function pendingConvictionChanges(
  edits: ConvictionEdits,
  holdings: Holding[],
): ConvictionChange[] {
  const saved = new Map(
    holdings.map((holding) => [
      holding.instrument.id,
      holding.instrument.conviction,
    ]),
  );
  return convictionEditsToChanges(edits).filter(
    (change) => saved.get(change.instrument_id) !== change.conviction,
  );
}

/** `1 change`, `3 changes`: the number that Save and Discard act on. */
export function convictionChangeCount(count: number): string {
  return `${formatGroupedNumber(count)} ${count === 1 ? "change" : "changes"}`;
}

/**
 * Says how many changes are unsaved and how many of them are out of sight.
 * Save and Discard act on all of them. A change can be missing from the list
 * itself when it was made on a watchlist row and the watchlist is off again.
 */
export function convictionEditsStatus(
  changes: ConvictionChange[],
  holdings: Holding[],
  visibleIds: ReadonlySet<number>,
): string | null {
  if (changes.length === 0) {
    return null;
  }

  const listedIds = new Set(holdings.map((holding) => holding.instrument.id));
  const hidden = changes.filter(
    (change) => !visibleIds.has(change.instrument_id),
  );
  const filtered = hidden.filter((change) =>
    listedIds.has(change.instrument_id),
  ).length;
  const unlisted = hidden.length - filtered;
  const outOfSight = [
    filtered > 0 ? `${formatGroupedNumber(filtered)} hidden by the filter` : "",
    unlisted > 0 ? `${formatGroupedNumber(unlisted)} not in this list` : "",
  ].filter(Boolean);
  const unsaved = `${formatGroupedNumber(changes.length)} unsaved ${changes.length === 1 ? "change" : "changes"}`;

  return outOfSight.length > 0
    ? `${unsaved}: ${outOfSight.join(", ")}`
    : unsaved;
}

/** Reassures that edits survive while the table cannot be shown. */
export function keptConvictionEditsNote(count: number): string | null {
  if (count === 0) {
    return null;
  }

  return count === 1
    ? "Your 1 unsaved change is kept."
    : `Your ${formatGroupedNumber(count)} unsaved changes are kept.`;
}
