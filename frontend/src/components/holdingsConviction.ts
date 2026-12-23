import { isOlderRevision, revisionLedger } from "../api/dataVersion";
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
  return edits[holding.instrument.id]?.to ?? holding.instrument.conviction;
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

/** One unsaved choice, and the saved value it was meant to replace. */
export interface ConvictionEdit {
  name: string;
  from: Conviction;
  to: Conviction;
  /** The data the choice was made on. Older data cannot overrule it. */
  revision: string;
}

/** Unsaved edits keyed by instrument id, all made on one ledger. */
export type ConvictionEdits = Record<number, ConvictionEdit>;

/** An edit that gave way, and why. */
export interface DroppedConvictionEdit {
  instrumentId: number;
  name: string;
  to: Conviction;
  reason: { changedTo: Conviction } | "deleted" | "otherLedger";
}

export interface ConvictionEditState {
  edits: ConvictionEdits;
  /**
   * Values written from here, with the first revision that contains each. They
   * stand in for what older data says.
   */
  justSaved: Record<number, { conviction: Conviction; revision: string }>;
  dropped: DroppedConvictionEdit[];
}

export const initialConvictionEditState: ConvictionEditState = {
  edits: {},
  justSaved: {},
  dropped: [],
};

export type ConvictionEditAction =
  | {
      type: "stage";
      instrumentId: number;
      name: string;
      saved: Conviction;
      conviction: Conviction;
      /** The data on screen when the choice was made. */
      revision: string;
    }
  | { type: "discard" }
  | {
      type: "saved";
      changes: ConvictionChange[];
      /** The first revision that contains the changes, if known. */
      revision: string | null;
    }
  /** `holdings` must list every instrument: a missing one was deleted. */
  | { type: "allHoldingsReceived"; revision: string; holdings: Holding[] }
  | { type: "droppedDismissed" };

export function convictionEditsReducer(
  state: ConvictionEditState,
  action: ConvictionEditAction,
): ConvictionEditState {
  switch (action.type) {
    case "stage": {
      const { instrumentId, name, saved, conviction, revision } = action;
      const { edits, dropped } = dropOtherLedgers(state, revision);
      delete edits[instrumentId];
      // Selecting the saved value again clears the pending change.
      if (conviction !== saved) {
        const written = state.justSaved[instrumentId]?.revision;
        edits[instrumentId] = {
          name,
          from: saved,
          to: conviction,
          revision:
            written && isOlderRevision(revision, written) ? written : revision,
        };
      }
      return {
        ...state,
        edits,
        dropped: dropped.filter((drop) => drop.instrumentId !== instrumentId),
      };
    }
    case "discard":
      return { ...state, edits: {} };
    case "saved": {
      const edits = { ...state.edits };
      const justSaved = { ...state.justSaved };
      for (const { instrument_id, conviction } of action.changes) {
        delete edits[instrument_id];
        if (action.revision !== null) {
          justSaved[instrument_id] = { conviction, revision: action.revision };
        }
      }
      return { ...state, edits, justSaved };
    }
    case "allHoldingsReceived":
      return reconcileEdits(state, action.revision, action.holdings);
    case "droppedDismissed":
      return { ...state, dropped: [] };
  }
}

/** Instrument ids mean other things in another ledger. */
function dropOtherLedgers(state: ConvictionEditState, revision: string) {
  const edits: ConvictionEdits = {};
  const dropped = [...state.dropped];
  for (const [key, edit] of Object.entries(state.edits)) {
    const instrumentId = Number(key);
    if (revisionLedger(edit.revision) === revisionLedger(revision)) {
      edits[instrumentId] = edit;
    } else {
      const { name, to } = edit;
      dropped.push({ instrumentId, name, to, reason: "otherLedger" });
    }
  }
  return { edits, dropped };
}

/**
 * Keeps only the edits whose saved value is still the one they were meant to
 * replace. An edit the data has caught up with is done; one that a newer value
 * or a deletion has overtaken gives way, and is reported. Data older than what
 * the edit was made on says nothing about it.
 */
function reconcileEdits(
  state: ConvictionEditState,
  revision: string,
  holdings: Holding[],
): ConvictionEditState {
  const saved = new Map(
    holdings.map(({ instrument }) => [instrument.id, instrument.conviction]),
  );
  const { edits, dropped } = dropOtherLedgers(state, revision);
  for (const [key, { name, from, to, revision: madeOn }] of Object.entries(
    edits,
  )) {
    const instrumentId = Number(key);
    const now = saved.get(instrumentId);
    if (now === from || isOlderRevision(revision, madeOn)) {
      continue;
    }
    delete edits[instrumentId];
    if (now !== to) {
      const reason = now === undefined ? "deleted" : { changedTo: now };
      dropped.push({ instrumentId, name, to, reason });
    }
  }

  return Object.keys(edits).length === Object.keys(state.edits).length
    ? state
    : { ...state, edits, dropped };
}

/** Holdings with the values a save has just written in place of older ones. */
export function withSavedConvictions(
  revision: string,
  holdings: Holding[],
  justSaved: ConvictionEditState["justSaved"],
): Holding[] {
  return holdings.map((holding) => {
    const saved = justSaved[holding.instrument.id];
    return saved && isOlderRevision(revision, saved.revision)
      ? {
          ...holding,
          instrument: { ...holding.instrument, conviction: saved.conviction },
        }
      : holding;
  });
}

/** Says why an unsaved change gave way. */
export function droppedConvictionNote({
  name,
  to,
  reason,
}: DroppedConvictionEdit): string {
  const what =
    reason === "deleted"
      ? `${name} no longer exists`
      : reason === "otherLedger"
        ? `${name} belongs to another ledger than the one now open`
        : `${name} was changed to ${convictionLabel(reason.changedTo)} elsewhere`;
  return `${what}, so your unsaved ${convictionLabel(to)} was dropped.`;
}

export function convictionEditsToChanges(
  edits: ConvictionEdits,
): ConvictionChange[] {
  return Object.entries(edits).map(([instrumentId, { from, to }]) => ({
    instrument_id: Number(instrumentId),
    conviction: to,
    expected_conviction: from,
  }));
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
